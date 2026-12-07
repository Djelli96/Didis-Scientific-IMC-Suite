//! Korrelation zwischen Kanälen: Pearson, Spearman, Kendall-τb, Matrix und
//! Kreuzkorrelation (Laufzeit, Phasenverschiebung über das Kreuzspektrum).

use crate::data::{Dataset, align_pair};
use crate::dsp::{self, correlation::xcorr, fft::rfft, window::Window};
use crate::report::{AnalysisOutput, DataBlock, PlotSpec, Series, Table, Value, fmt_num};

use super::frequency;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Pearson,
    Spearman,
    Kendall,
}

impl Method {
    pub const ALL: [Method; 3] = [Method::Pearson, Method::Spearman, Method::Kendall];
    pub fn name(self) -> &'static str {
        match self {
            Method::Pearson => "Pearson",
            Method::Spearman => "Spearman",
            Method::Kendall => "Kendall τb",
        }
    }
}

pub fn pearson(a: &[f64], b: &[f64]) -> f64 {
    let n = a.len().min(b.len());
    if n < 2 {
        return f64::NAN;
    }
    let (ma, mb) = (dsp::mean(&a[..n]), dsp::mean(&b[..n]));
    let (mut sab, mut saa, mut sbb) = (0.0, 0.0, 0.0);
    for i in 0..n {
        let (da, db) = (a[i] - ma, b[i] - mb);
        sab += da * db;
        saa += da * da;
        sbb += db * db;
    }
    if saa == 0.0 || sbb == 0.0 { f64::NAN } else { sab / (saa * sbb).sqrt() }
}

fn ranks(x: &[f64]) -> Vec<f64> {
    let mut idx: Vec<usize> = (0..x.len()).collect();
    idx.sort_by(|&a, &b| x[a].total_cmp(&x[b]));
    let mut r = vec![0.0; x.len()];
    let mut i = 0;
    while i < idx.len() {
        let mut j = i;
        while j + 1 < idx.len() && x[idx[j + 1]] == x[idx[i]] {
            j += 1;
        }
        let avg = (i + j) as f64 / 2.0 + 1.0;
        for k in i..=j {
            r[idx[k]] = avg;
        }
        i = j + 1;
    }
    r
}

pub fn spearman(a: &[f64], b: &[f64]) -> f64 {
    let n = a.len().min(b.len());
    pearson(&ranks(&a[..n]), &ranks(&b[..n]))
}

/// Kendall τb in O(n log n) (Knight 1966).
pub fn kendall(a: &[f64], b: &[f64]) -> f64 {
    let n = a.len().min(b.len());
    if n < 2 {
        return f64::NAN;
    }
    let mut idx: Vec<usize> = (0..n).collect();
    idx.sort_by(|&i, &j| a[i].total_cmp(&a[j]).then(b[i].total_cmp(&b[j])));
    let pairs = |cnt: u64| cnt * (cnt.saturating_sub(1)) / 2;
    // Bindungen in a und gemeinsame Bindungen
    let (mut t_a, mut t_ab) = (0u64, 0u64);
    let mut i = 0;
    while i < n {
        let mut j = i;
        while j + 1 < n && a[idx[j + 1]] == a[idx[i]] {
            j += 1;
        }
        t_a += pairs((j - i + 1) as u64);
        let mut k = i;
        while k <= j {
            let mut m = k;
            while m < j && b[idx[m + 1]] == b[idx[k]] {
                m += 1;
            }
            t_ab += pairs((m - k + 1) as u64);
            k = m + 1;
        }
        i = j + 1;
    }
    // Vertauschungen beim Sortieren nach b zählen (Mergesort)
    let mut ys: Vec<f64> = idx.iter().map(|&i| b[i]).collect();
    let swaps = merge_count(&mut ys);
    let mut t_b = 0u64;
    let mut i = 0;
    while i < n {
        let mut j = i;
        while j + 1 < n && ys[j + 1] == ys[i] {
            j += 1;
        }
        t_b += pairs((j - i + 1) as u64);
        i = j + 1;
    }
    let n0 = pairs(n as u64);
    let num = n0 as f64 - t_a as f64 - t_b as f64 + t_ab as f64 - 2.0 * swaps as f64;
    let den = ((n0 - t_a) as f64 * (n0 - t_b) as f64).sqrt();
    if den == 0.0 { f64::NAN } else { num / den }
}

fn merge_count(v: &mut [f64]) -> u64 {
    let n = v.len();
    if n < 2 {
        return 0;
    }
    let mid = n / 2;
    let mut c = merge_count(&mut v[..mid]) + merge_count(&mut v[mid..]);
    let mut merged = Vec::with_capacity(n);
    let (mut i, mut j) = (0, mid);
    while i < mid && j < n {
        if v[j] < v[i] {
            merged.push(v[j]);
            c += (mid - i) as u64;
            j += 1;
        } else {
            merged.push(v[i]);
            i += 1;
        }
    }
    merged.extend_from_slice(&v[i..mid]);
    merged.extend_from_slice(&v[j..n]);
    v.copy_from_slice(&merged);
    c
}

pub fn coefficient(m: Method, a: &[f64], b: &[f64]) -> f64 {
    match m {
        Method::Pearson => pearson(a, b),
        Method::Spearman => spearman(a, b),
        Method::Kendall => {
            // Kendall auf max. 100 000 Werten (Rechenzeit / Speicher)
            let step = (a.len() / 100_000).max(1);
            let a2: Vec<f64> = a.iter().step_by(step).copied().collect();
            let b2: Vec<f64> = b.iter().step_by(step).copied().collect();
            kendall(&a2, &b2)
        }
    }
}

/// Korrelationsmatrix aller Kanäle (paarweise zeitlich ausgerichtet).
pub fn matrix(ds: &Dataset, names: &[String], method: Method) -> AnalysisOutput {
    let chans: Vec<_> = names.iter().filter_map(|n| ds.find(n)).collect();
    let k = chans.len();
    let mut m = vec![vec![f64::NAN; k]; k];
    let mut problems = Vec::new();
    for i in 0..k {
        m[i][i] = 1.0;
        for j in i + 1..k {
            match align_pair(chans[i], chans[j]) {
                Ok((a, b, _)) => {
                    let r = coefficient(method, &a, &b);
                    m[i][j] = r;
                    m[j][i] = r;
                }
                Err(e) => problems.push(e.to_string()),
            }
        }
    }
    let labels: Vec<String> = chans.iter().map(|c| c.name.clone()).collect();
    let mut out = AnalysisOutput::new(
        tr!("Korrelation", "Correlation"),
        tr_fmt!("Korrelationsmatrix ({})", "Correlation matrix ({})", method.name()),
        tr!("alle Kanäle", "All channels"),
    );
    let mut headers = vec![String::new()];
    headers.extend(labels.iter().cloned());
    let mut t = Table {
        title: tr!("Korrelationskoeffizienten", "Correlation coefficients").into(),
        headers,
        ..Default::default()
    };
    for i in 0..k {
        let mut row = vec![Value::Text(labels[i].clone())];
        row.extend(m[i].iter().map(|v| Value::Num(*v)));
        t.rows.push(row);
    }
    out.tables.push(t);
    out.summary.extend(problems);
    out.plots.push(PlotSpec::Matrix {
        title: tr_fmt!("Korrelationsmatrix ({})", "Correlation matrix ({})", method.name()),
        labels,
        values: m,
    });
    out
}

/// Kreuzkorrelation zweier Kanäle mit Laufzeit, Phasenverschiebung und Synchronität.
pub fn cross(ds: &Dataset, a_name: &str, b_name: &str) -> anyhow::Result<AnalysisOutput> {
    let a = ds
        .find(a_name)
        .ok_or_else(|| anyhow::anyhow!(tr_fmt!("Kanal '{a_name}' nicht gefunden", "Channel '{a_name}' not found")))?;
    let b = ds
        .find(b_name)
        .ok_or_else(|| anyhow::anyhow!(tr_fmt!("Kanal '{b_name}' nicht gefunden", "Channel '{b_name}' not found")))?;
    let (va, vb, fs) = align_pair(a, b)?;
    let xa = dsp::detrend_constant(&va);
    let xb = dsp::detrend_constant(&vb);
    let norm = xa.iter().map(|v| v * v).sum::<f64>().sqrt() * xb.iter().map(|v| v * v).sum::<f64>().sqrt();
    anyhow::ensure!(
        va[1..].iter().any(|v| *v != va[0]) && vb[1..].iter().any(|v| *v != vb[0]),
        tr_fmt!(
            "Kreuzkorrelation für '{a_name}' und '{b_name}' nicht definiert: mindestens ein Signal ist konstant",
            "Cross-correlation is undefined for '{a_name}' and '{b_name}': at least one signal is constant"
        )
    );
    anyhow::ensure!(
        norm.is_finite() && norm > 0.0,
        tr_fmt!(
            "Kreuzkorrelation für '{a_name}' und '{b_name}' kann nicht normiert werden",
            "Cross-correlation cannot be normalized for '{a_name}' and '{b_name}'"
        )
    );
    let (lags, r) = xcorr(&xa, &xb);
    let rn: Vec<f64> = r.iter().map(|v| v / norm).collect();
    let (imax, _) = rn.iter().enumerate().max_by(|x, y| x.1.abs().total_cmp(&y.1.abs())).unwrap();
    // Sub-Sample-Verfeinerung per Parabel
    let frac = if imax > 0 && imax + 1 < rn.len() {
        let (l, c, rr) = (rn[imax - 1].abs(), rn[imax].abs(), rn[imax + 1].abs());
        let d = l - 2.0 * c + rr;
        if d.abs() > 1e-300 { 0.5 * (l - rr) / d } else { 0.0 }
    } else {
        0.0
    };
    let lag = lags[imax] as f64 + frac;
    let shift_s = lag / fs;

    // Phasenverschiebung bei der dominanten Frequenz aus dem Kreuzspektrum
    let sp = frequency::spectrum(&xa, fs, Window::Hann, 0);
    let k = ((sp.dominant_freq / fs) * xa.len() as f64).round() as usize;
    let w = Window::Hann.coefficients(xa.len());
    let fa = rfft(&xa.iter().zip(&w).map(|(x, w)| x * w).collect::<Vec<_>>());
    let fb = rfft(&xb.iter().zip(&w).map(|(x, w)| x * w).collect::<Vec<_>>());
    let phase_deg = if k < fa.len() { (fa[k] * fb[k].conj()).arg().to_degrees() } else { f64::NAN };

    let pair = format!("{a_name} / {b_name}");
    let mut out = AnalysisOutput::new(tr!("Korrelation", "Correlation"), tr!("Kreuzkorrelation", "Cross-correlation"), pair.clone());
    out.tables.push(Table::key_values(
        tr!("Ergebnis", "Result"),
        vec![
            (tr!("Ausgewertete Werte (überlappend)", "Samples in the overlap"), va.len().into(), ""),
            (
                tr!("Pearson-Korrelation (ohne Versatz)", "Pearson correlation (zero lag)"),
                pearson(&va, &vb).into(),
                "",
            ),
            (
                tr!("Max. normierte Kreuzkorrelation (Synchronität)", "Peak normalized cross-correlation"),
                rn[imax].into(),
                "",
            ),
            (tr!("Versatz", "Lag"), lag.into(), "Samples"),
            (tr!("Zeitversatz", "Time lag"), shift_s.into(), "s"),
            (tr!("Dominante Frequenz", "Dominant frequency"), sp.dominant_freq.into(), "Hz"),
            (
                tr!("Phasenverschiebung bei dieser Frequenz", "Phase shift at this frequency"),
                phase_deg.into(),
                "°",
            ),
        ],
    ));
    out.summary.push(tr_fmt!(
        "{a_name} ist gegenüber {b_name} um {} ms {} (Korrelation {}).",
        "{a_name} is {} ms {} relative to {b_name} (correlation {}).",
        fmt_num(shift_s.abs() * 1000.0),
        if shift_s >= 0.0 {
            tr!("verzögert", "behind")
        } else {
            tr!("voraus", "ahead")
        },
        fmt_num(rn[imax])
    ));
    let lag_s: Vec<f64> = lags.iter().map(|l| *l as f64 / fs).collect();
    let (lx, ly) = dsp::decimate_minmax(&lag_s, &rn, 4000);
    out.plots.push(
        PlotSpec::xy(
            tr_fmt!("Kreuzkorrelation {pair}", "Cross-correlation {pair}"),
            tr!("Verschiebung [s]", "Lag [s]"),
            tr!("normierte Korrelation", "Normalized correlation"),
            vec![Series::line("r(τ)", lx, ly)],
        )
        .with_vlines(vec![(shift_s, format!("{} s", fmt_num(shift_s)))]),
    );
    let ta: Vec<f64> = (0..va.len()).map(|i| i as f64 / fs).collect();
    let (x1, y1) = dsp::decimate_minmax(&ta, &va, 3000);
    let (x2, y2) = dsp::decimate_minmax(&ta, &vb, 3000);
    out.plots.push(PlotSpec::xy(
        tr_fmt!("Zeitverlauf {pair}", "Time traces: {pair}"),
        tr!("Zeit ab Überlappungsbeginn [s]", "Time since start of overlap [s]"),
        tr!("Wert", "Value"),
        vec![Series::line(a_name, x1, y1), Series::line(b_name, x2, y2)],
    ));
    out.data.push(DataBlock {
        name: tr_fmt!("XKorr {}", "XCorr {}", pair),
        columns: vec![
            (tr!("Verschiebung [s]", "Lag [s]").into(), lx_full(&lag_s, 200_000)),
            ("r".into(), lx_full(&rn, 200_000)),
        ],
        chart: false,
        log_y: false,
    });
    Ok(out)
}

fn lx_full(v: &[f64], max: usize) -> Vec<f64> {
    let step = (v.len() / max).max(1);
    v.iter().step_by(step).copied().collect()
}

/// Paaranalyse für Kanalpaare wie xl/xr und yl/yr (Namen ohne Groß-/Kleinschreibung).
pub fn standard_pairs(ds: &Dataset, pairs: &[(&str, &str)]) -> (Vec<AnalysisOutput>, Vec<String>) {
    let mut outs = Vec::new();
    let mut missing = Vec::new();
    for (a, b) in pairs {
        match (ds.find_loose(a), ds.find_loose(b)) {
            (Some(ca), Some(cb)) => match cross(ds, &ca.name.clone(), &cb.name.clone()) {
                Ok(o) => outs.push(o),
                Err(e) => missing.push(format!("{a}/{b}: {e}")),
            },
            _ => missing.push(tr_fmt!("Kanalpaar {a}/{b} nicht im Datensatz", "Channel pair {a}/{b} not in the dataset")),
        }
    }
    (outs, missing)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::{Channel, XAxis};

    #[test]
    fn rank_correlations() {
        let a = [1.0, 2.0, 3.0, 4.0, 5.0];
        let b = [2.0, 1.0, 4.0, 3.0, 5.0];
        assert!((spearman(&a, &b) - 0.8).abs() < 1e-12);
        assert!((kendall(&a, &b) - 0.6).abs() < 1e-12);
        // mit Bindungen: C = 7, D = 1, je eine Bindung in x und y → τb = 6/9
        let c = [1.0, 2.0, 2.0, 3.0, 4.0];
        let d = [1.0, 3.0, 2.0, 2.0, 4.0];
        assert!((kendall(&c, &d) - 2.0 / 3.0).abs() < 1e-12);
    }

    #[test]
    fn cross_detects_delay() {
        let fs = 1000.0;
        let sig = |shift: f64| -> Vec<f64> {
            (0..4000)
                .map(|i| {
                    (2.0 * std::f64::consts::PI * 7.0 * (i as f64 / fs - shift)).sin()
                        + 0.3 * (2.0 * std::f64::consts::PI * 31.0 * (i as f64 / fs - shift)).sin()
                })
                .collect()
        };
        let mk = |name: &str, v: Vec<f64>| Channel {
            name: name.into(),
            unit: "V".into(),
            comment: String::new(),
            values: v,
            x: XAxis::Uniform { dx: 1.0 / fs, x0: 0.0 },
            x_is_time: true,
            x_unit: "s".into(),
            source_x_unit: "s".into(),
            metadata: Default::default(),
        };
        let ds = Dataset {
            channels: vec![mk("a", sig(0.010)), mk("b", sig(0.0))],
            ..Default::default()
        };
        let out = cross(&ds, "a", "b").unwrap();
        let shift = match &out.tables[0].rows[4][1] {
            Value::Num(v) => *v,
            _ => panic!(),
        };
        assert!((shift - 0.010).abs() < 0.0005, "shift = {shift}");
    }

    #[test]
    fn cross_rejects_constant_signals_instead_of_reporting_a_delay() {
        let a = Channel {
            name: "a".into(),
            unit: "V".into(),
            comment: String::new(),
            values: vec![0.1; 100],
            x: XAxis::Uniform { dx: 0.001, x0: 0.0 },
            x_is_time: true,
            x_unit: "s".into(),
            source_x_unit: "s".into(),
            metadata: Default::default(),
        };
        let mut b = a.clone();
        b.name = "b".into();
        b.values[30] = 1.0;
        let ds = Dataset {
            channels: vec![a, b],
            ..Default::default()
        };
        let err = cross(&ds, "a", "b").unwrap_err();
        assert!(err.to_string().contains("konstant"));
    }
}
