//! Betriebsfestigkeit: Rainflow-Zählung nach ASTM E1049-85 (Drei-Punkt-Verfahren),
//! Schwingbreiten-Kollektiv, Rainflow-Matrix und lineare Schadensakkumulation (Miner).
//! Typisch für Dehnungs- (DMS), Kraft-, Spannungs- oder Druckkanäle.

use anyhow::{Result, ensure};

use crate::{
    data::Channel,
    report::{AnalysisOutput, DataBlock, PlotSpec, Series, SeriesStyle, Table, fmt_num},
};

use super::{
    Signal,
    acquisition::{BoundaryKind, review_channel},
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cycle {
    /// Schwingbreite (Doppelamplitude)
    pub range: f64,
    pub mean: f64,
    /// 1,0 = Vollzyklus, 0,5 = Halbzyklus
    pub count: f64,
}

/// Umkehrpunkte (lokale Extrema); Plateaus werden zusammengefasst.
pub fn turning_points(x: &[f64]) -> Vec<f64> {
    let mut tp: Vec<f64> = Vec::new();
    for &v in x.iter().filter(|v| v.is_finite()) {
        match tp.len() {
            0 => tp.push(v),
            1 => {
                if v != tp[0] {
                    tp.push(v)
                }
            }
            _ => {
                let n = tp.len();
                let (a, b) = (tp[n - 2], tp[n - 1]);
                if v == b {
                    continue;
                }
                if (b - a) * (v - b) > 0.0 {
                    // gleiche Richtung → letzter Punkt war kein Extremum
                    tp[n - 1] = v;
                } else {
                    tp.push(v);
                }
            }
        }
    }
    tp
}

/// Rainflow-Zählung nach ASTM E1049-85, Abschnitt 5.4.4.
pub fn rainflow(x: &[f64]) -> Vec<Cycle> {
    count_reversals(turning_points(x))
}

fn count_reversals(points: impl IntoIterator<Item = f64>) -> Vec<Cycle> {
    let mut stack: Vec<f64> = Vec::new();
    let mut cycles = Vec::new();
    for p in points {
        stack.push(p);
        while stack.len() >= 3 {
            let n = stack.len();
            let xr = (stack[n - 1] - stack[n - 2]).abs();
            let yr = (stack[n - 2] - stack[n - 3]).abs();
            if xr < yr {
                break;
            }
            let mean = stack[n - 2].midpoint(stack[n - 3]);
            if n == 3 {
                // Y enthält den Startpunkt → Halbzyklus, Startpunkt verwerfen
                cycles.push(Cycle { range: yr, mean, count: 0.5 });
                stack.remove(0);
            } else {
                cycles.push(Cycle { range: yr, mean, count: 1.0 });
                let last = stack.pop().unwrap();
                stack.pop();
                stack.pop();
                stack.push(last);
            }
        }
    }
    for w in stack.windows(2) {
        cycles.push(Cycle {
            range: (w[1] - w[0]).abs(),
            mean: w[1].midpoint(w[0]),
            count: 0.5,
        });
    }
    cycles
}

#[derive(Clone, Copy, Debug)]
pub struct MatrixBounds {
    pub amplitude: [f64; 2],
    pub mean: [f64; 2],
}

impl Default for MatrixBounds {
    fn default() -> Self {
        Self {
            amplitude: [0.0, 1.0],
            mean: [-1.0, 1.0],
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct MatrixSettings {
    pub amplitude_bins: usize,
    pub mean_bins: usize,
    /// Full peak-to-valley reversal size in the original measurement unit.
    pub hysteresis: f64,
    pub bounds: Option<MatrixBounds>,
}

impl Default for MatrixSettings {
    fn default() -> Self {
        Self {
            amplitude_bins: 20,
            mean_bins: 20,
            hysteresis: 0.0,
            bounds: None,
        }
    }
}

#[derive(Debug)]
pub struct RainflowMatrix {
    pub amplitude_edges: Vec<f64>,
    pub mean_edges: Vec<f64>,
    /// Rows correspond to amplitude bins and columns to mean bins.
    pub counts: Vec<Vec<f64>>,
    pub outside: f64,
    pub reversals: usize,
    pub runs: usize,
    pub nonfinite: usize,
}

impl RainflowMatrix {
    pub fn included(&self) -> f64 {
        self.counts.iter().flatten().sum()
    }
}

/// Keep an extreme only after a reversal has moved far enough in the
/// opposite direction. Small excursions are suppressed before counting.
fn hysteresis_reversals(values: &[f64], hysteresis: f64) -> Vec<f64> {
    if hysteresis == 0.0 {
        return turning_points(values);
    }
    let Some((&first, rest)) = values.split_first() else { return Vec::new() };
    let mut remaining = rest.iter().copied();
    let (mut low, mut high) = (first, first);
    let mut points = Vec::new();
    let (mut rising, mut extreme) = loop {
        let Some(value) = remaining.next() else { return points };
        if value - low >= hysteresis {
            points.push(low);
            break (true, value);
        }
        if high - value >= hysteresis {
            points.push(high);
            break (false, value);
        }
        low = low.min(value);
        high = high.max(value);
    };
    for value in remaining {
        if (rising && value >= extreme) || (!rising && value <= extreme) {
            extreme = value;
        } else if (value - extreme).abs() >= hysteresis {
            points.push(extreme);
            extreme = value;
            rising = !rising;
        }
    }
    points.push(extreme);
    points
}

fn acquisition_cuts(channel: &Channel) -> Result<Vec<usize>> {
    let mut cuts = vec![0];
    if !channel.metadata.segments.is_empty() {
        let review = review_channel(channel, None);
        ensure!(
            review.invalid_segments == 0,
            tr!("Ungültige Aufnahmesegment-Metadaten", "Invalid acquisition segment metadata")
        );
        for boundary in review.boundaries {
            ensure!(
                !matches!(boundary.kind, BoundaryKind::OverlappingIndexes),
                tr!("Überlappende Aufnahmesegmente", "Overlapping acquisition segments")
            );
            let left = &review.segments[boundary.left_segment - 1];
            let right = &review.segments[boundary.right_segment - 1];
            cuts.extend([left.first_sample + left.samples, right.first_sample]);
        }
    }
    cuts.push(channel.len());
    cuts.sort_unstable();
    cuts.dedup();
    Ok(cuts)
}

fn edges([low, high]: [f64; 2], bins: usize) -> Result<Vec<f64>> {
    ensure!(
        low.is_finite() && high.is_finite() && low < high,
        tr!(
            "Klassenintervalle benötigen endliche, aufsteigende Grenzen",
            "Each class interval needs finite increasing limits"
        )
    );
    let span = high - low;
    ensure!(span.is_finite(), tr!("Das Klassenintervall ist zu breit", "Class interval is too wide"));
    let edges: Vec<_> = (0..bins).map(|i| low + span * (i as f64 / bins as f64)).chain([high]).collect();
    ensure!(
        edges.windows(2).all(|pair| pair[0] < pair[1]),
        tr!(
            "Das Klassenintervall ist für die gewählte Klassenanzahl zu schmal",
            "Class interval is too narrow for the chosen number of bins"
        )
    );
    Ok(edges)
}

fn classify(edges: &[f64], value: f64) -> Option<usize> {
    let last = edges.len() - 1;
    (value >= edges[0] && value <= edges[last]).then(|| (edges.partition_point(|edge| *edge <= value) - 1).min(last - 1))
}

/// Count amplitude (half range) × mean from original, ordered measurements.
/// Missing samples and documented discontinuities split independent runs.
pub fn rainflow_matrix(channel: &Channel, settings: MatrixSettings) -> Result<RainflowMatrix> {
    ensure!(
        (2..=128).contains(&settings.amplitude_bins) && (2..=128).contains(&settings.mean_bins),
        tr!("Je Achse sind 2 bis 128 Klassen zulässig", "Use 2 to 128 bins per axis")
    );
    ensure!(
        settings.hysteresis.is_finite() && settings.hysteresis >= 0.0,
        tr!("Die Hysterese muss endlich und nichtnegativ sein", "Hysteresis must be finite and nonnegative")
    );
    let cuts = acquisition_cuts(channel)?;
    let mut cycles = Vec::new();
    let mut reversals = 0;
    let mut runs = 0;
    for run in cuts
        .windows(2)
        .flat_map(|edge| channel.values[edge[0]..edge[1]].split(|value| !value.is_finite()))
        .filter(|run| run.len() > 1)
    {
        let points = hysteresis_reversals(run, settings.hysteresis);
        reversals += points.len();
        runs += 1;
        cycles.extend(count_reversals(points));
    }
    ensure!(
        runs > 0,
        tr!(
            "Kein Abschnitt mit mindestens zwei aufeinanderfolgenden gültigen Werten",
            "No run of at least two consecutive valid samples"
        )
    );
    ensure!(
        cycles.iter().all(|c| c.range.is_finite() && c.mean.is_finite()),
        tr!(
            "Ein Lastwechsel liegt außerhalb des darstellbaren Zahlenbereichs",
            "A cycle is outside the representable numeric range"
        )
    );

    let bounds = settings.bounds.unwrap_or_else(|| natural_bounds(&cycles, channel));
    ensure!(
        bounds.amplitude[0] >= 0.0,
        tr!("Amplitudenklassen dürfen nicht negativ sein", "Amplitude classes must be nonnegative")
    );
    let amplitude_edges = edges(bounds.amplitude, settings.amplitude_bins)?;
    let mean_edges = edges(bounds.mean, settings.mean_bins)?;
    let mut counts = vec![vec![0.0; settings.mean_bins]; settings.amplitude_bins];
    let mut outside = 0.0;
    for cycle in cycles {
        if let Some((amplitude, mean)) = classify(&amplitude_edges, cycle.range * 0.5).zip(classify(&mean_edges, cycle.mean)) {
            counts[amplitude][mean] += cycle.count;
        } else {
            outside += cycle.count;
        }
    }
    Ok(RainflowMatrix {
        amplitude_edges,
        mean_edges,
        counts,
        outside,
        reversals,
        runs,
        nonfinite: channel.values.iter().filter(|value| !value.is_finite()).count(),
    })
}

fn natural_bounds(cycles: &[Cycle], channel: &Channel) -> MatrixBounds {
    let mean = channel.values.iter().copied().find(|value| value.is_finite()).unwrap_or_default();
    let (mut low, mut high) = cycles
        .iter()
        .map(|cycle| cycle.mean)
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), mean| (low.min(mean), high.max(mean)));
    if cycles.is_empty() {
        (low, high) = (mean, mean);
    }
    if low == high {
        let pad = low.abs().max(1.0) * 0.01;
        low = (low - pad).max(-f64::MAX);
        high = (high + pad).min(f64::MAX);
    }
    let max_amplitude = cycles.iter().map(|cycle| cycle.range * 0.5).fold(0.0, f64::max);
    MatrixBounds {
        amplitude: [0.0, if max_amplitude > 0.0 { max_amplitude } else { 1.0 }],
        mean: [low, high],
    }
}

pub fn rainflow_matrix_analysis(channel: &Channel, settings: MatrixSettings) -> Result<AnalysisOutput> {
    let matrix = rainflow_matrix(channel, settings)?;
    let unit = channel.unit.as_str();
    let title = tr!("Rainflow-Matrix: Amplitude × Mittelwert", "Rainflow matrix: amplitude × mean");
    let mut result = AnalysisOutput::new(tr!("Betriebsfestigkeit", "Fatigue"), title, channel.label());
    result.summary.push(tr_fmt!(
        "{} gewichtete Zyklen in der Matrix, {} außerhalb der Klassen.",
        "{} weighted cycles in the matrix, {} outside the class limits.",
        fmt_num(matrix.included()),
        fmt_num(matrix.outside)
    ));
    if matrix.runs > 1 || matrix.nonfinite > 0 {
        result.summary.push(tr_fmt!(
            "{} getrennte Abschnitte ausgewertet, {} ungültige Werte ausgelassen. Kein Lastwechsel wird über eine Lücke gezählt.",
            "{} separate runs analyzed, {} invalid values omitted. No load cycle is counted across a gap.",
            matrix.runs,
            matrix.nonfinite
        ));
    }

    let mut metrics = Table::key_values(
        tr!("Klassierung", "Classification"),
        vec![
            (
                tr!("Grenzen", "Limits"),
                if settings.bounds.is_some() {
                    tr!("Fest", "Fixed")
                } else {
                    tr!("Automatisch", "Automatic")
                }
                .into(),
                "",
            ),
            (tr!("Hysterese (Schwingbreite)", "Hysteresis (full range)"), settings.hysteresis.into(), unit),
            (tr!("Umkehrpunkte", "Reversals"), matrix.reversals.into(), ""),
            (tr!("Amplitudenklassen", "Amplitude bins"), settings.amplitude_bins.into(), ""),
            (tr!("Mittelwertklassen", "Mean bins"), settings.mean_bins.into(), ""),
            (tr!("Amplitude von", "Minimum amplitude"), matrix.amplitude_edges[0].into(), unit),
            (
                tr!("Amplitude bis", "Maximum amplitude"),
                (*matrix.amplitude_edges.last().unwrap()).into(),
                unit,
            ),
            (tr!("Mittelwert von", "Minimum mean"), matrix.mean_edges[0].into(), unit),
            (tr!("Mittelwert bis", "Maximum mean"), (*matrix.mean_edges.last().unwrap()).into(), unit),
            (tr!("Zyklen in der Matrix", "Cycles in matrix"), matrix.included().into(), ""),
            (tr!("Zyklen außerhalb", "Cycles outside"), matrix.outside.into(), ""),
        ],
    );
    metrics.note = Some(
        tr!(
            "Amplitude = halbe Schwingbreite; Halbzyklen zählen 0,5. Eine Klasse enthält ihre Untergrenze und nur die letzte Klasse auch ihre Obergrenze.",
            "Amplitude is half the cycle range; half cycles count as 0.5. A bin includes its lower bound and only the final bin also includes its upper bound."
        )
        .into(),
    );
    result.tables.push(metrics);
    result.data.push(matrix_cells(&matrix, unit));
    result.plots.push(PlotSpec::Heatmap {
        title: format!("{title} – {}", channel.name),
        x_label: tr_fmt!("Mittelwert [{unit}]", "Mean [{unit}]"),
        y_label: tr_fmt!("Amplitude [{unit}]", "Amplitude [{unit}]"),
        z_label: tr!("Schwingspiele", "Cycles").into(),
        x: matrix.mean_edges.windows(2).map(|pair| pair[0].midpoint(pair[1])).collect(),
        y: matrix.amplitude_edges.windows(2).map(|pair| pair[0].midpoint(pair[1])).collect(),
        z: matrix.counts,
        log_y: false,
    });
    Ok(result)
}

fn matrix_cells(matrix: &RainflowMatrix, unit: &str) -> DataBlock {
    let cells = (matrix.mean_edges.len() - 1) * (matrix.amplitude_edges.len() - 1);
    let mut amp_low = Vec::with_capacity(cells);
    let mut amp_high = Vec::with_capacity(cells);
    let mut mean_low = Vec::with_capacity(cells);
    let mut mean_high = Vec::with_capacity(cells);
    let mut counts = Vec::with_capacity(cells);
    for (amplitude, row) in matrix.amplitude_edges.windows(2).zip(&matrix.counts) {
        for (mean, &count) in matrix.mean_edges.windows(2).zip(row) {
            amp_low.push(amplitude[0]);
            amp_high.push(amplitude[1]);
            mean_low.push(mean[0]);
            mean_high.push(mean[1]);
            counts.push(count);
        }
    }
    DataBlock {
        name: tr!("Rainflow-Klassen", "Rainflow bins").into(),
        columns: vec![
            (tr_fmt!("Amplitude Untergrenze [{unit}]", "Amplitude lower bound [{unit}]"), amp_low),
            (tr_fmt!("Amplitude Obergrenze [{unit}]", "Amplitude upper bound [{unit}]"), amp_high),
            (tr_fmt!("Mittelwert Untergrenze [{unit}]", "Mean lower bound [{unit}]"), mean_low),
            (tr_fmt!("Mittelwert Obergrenze [{unit}]", "Mean upper bound [{unit}]"), mean_high),
            (tr!("Schwingspiele", "Cycles").into(), counts),
        ],
        chart: false,
        log_y: false,
    }
}

/// Wöhlerlinie in Basquin-Form: N = N_ref · (S_ref / S)^k, S = Schwingbreite.
#[derive(Clone, Copy, Debug)]
pub struct SnCurve {
    /// Neigung k (Stahl typ. 3–5, geschweißt 3)
    pub slope: f64,
    /// Schwingbreite am Bezugspunkt (Einheit des Kanals)
    pub s_ref: f64,
    /// Bruchlastwechsel am Bezugspunkt (z. B. 2·10⁶)
    pub n_ref: f64,
    /// Dauerfestigkeit als Schwingbreite; darunter keine Schädigung (Miner original).
    /// `None` = Miner elementar (alle Schwingspiele schädigen).
    pub endurance: Option<f64>,
}

impl SnCurve {
    pub fn cycles_to_failure(&self, range: f64) -> f64 {
        if range <= 0.0 {
            return f64::INFINITY;
        }
        if let Some(e) = self.endurance
            && range < e
        {
            return f64::INFINITY;
        }
        self.n_ref * (self.s_ref / range).powf(self.slope)
    }
}

pub fn damage(cycles: &[Cycle], sn: &SnCurve) -> f64 {
    cycles.iter().map(|c| c.count / sn.cycles_to_failure(c.range)).sum()
}

pub fn rainflow_analysis(sig: &Signal, n_bins: usize, sn: Option<SnCurve>) -> AnalysisOutput {
    rainflow_report(
        &sig.name,
        &sig.unit,
        sig.label(),
        sig.duration(),
        sig.values.split(|sample| !sample.is_finite()),
        n_bins,
        sn,
    )
}

/// Analyze acquired values without bridging NaN or known acquisition gaps.
pub fn rainflow_channel_analysis(channel: &Channel, n_bins: usize, sn: Option<SnCurve>) -> Result<AnalysisOutput> {
    let cuts = acquisition_cuts(channel)?;
    let runs = cuts
        .windows(2)
        .flat_map(|edge| channel.values[edge[0]..edge[1]].split(|value| !value.is_finite()));
    Ok(rainflow_report(
        &channel.name,
        &channel.unit,
        channel.label(),
        if channel.x_is_time { channel.duration() } else { 0.0 },
        runs,
        n_bins,
        sn,
    ))
}

fn rainflow_report<'a>(
    name: &str,
    u: &str,
    label: String,
    duration: f64,
    runs: impl Iterator<Item = &'a [f64]>,
    n_bins: usize,
    sn: Option<SnCurve>,
) -> AnalysisOutput {
    let mut cycles = Vec::new();
    let mut reversals = 0;
    for run in runs {
        let points = turning_points(run);
        reversals += points.len();
        cycles.extend(count_reversals(points));
    }
    let n_bins = n_bins.clamp(4, 200);
    let total: f64 = cycles.iter().map(|c| c.count).sum();
    let max_range = cycles.iter().map(|c| c.range).fold(0.0, f64::max);
    let mut out = AnalysisOutput::new(
        tr!("Betriebsfestigkeit", "Fatigue"),
        tr!("Rainflow-Zählung (ASTM E1049)", "Rainflow counting (ASTM E1049)"),
        label,
    );

    // Kollektiv: Schwingbreiten-Klassen
    let width = if max_range > 0.0 { max_range / n_bins as f64 } else { 1.0 };
    let mut counts = vec![0.0; n_bins];
    for c in &cycles {
        let k = ((c.range / width) as usize).min(n_bins - 1);
        counts[k] += c.count;
    }
    let centers: Vec<f64> = (0..n_bins).map(|k| (k as f64 + 0.5) * width).collect();
    // Summenhäufigkeit (Überschreitungen) – klassisches Lastkollektiv
    let mut cum = vec![0.0; n_bins];
    let mut acc = 0.0;
    for k in (0..n_bins).rev() {
        acc += counts[k];
        cum[k] = acc;
    }

    let mut rows = vec![
        (tr!("Umkehrpunkte", "Reversals"), reversals.into(), ""),
        (tr!("Schwingspiele gesamt", "Total cycles"), total.into(), ""),
        (
            tr!("davon Halbzyklen", "Of which half cycles"),
            cycles.iter().filter(|c| c.count == 0.5).count().into(),
            "",
        ),
        (tr!("Größte Schwingbreite", "Largest cycle range"), max_range.into(), u),
        (tr!("Klassenbreite", "Bin width"), width.into(), u),
    ];
    if let Some(sn) = sn {
        let d = damage(&cycles, &sn);
        let k = sn.slope;
        let s_eq = if total > 0.0 {
            (cycles.iter().map(|c| c.count * c.range.powf(k)).sum::<f64>() / total).powf(1.0 / k)
        } else {
            0.0
        };
        rows.push((tr!("Wöhlerlinie Neigung k", "S–N curve slope k"), k.into(), ""));
        rows.push((tr!("Bezugspunkt der Schwingbreite S_ref", "Reference range S_ref"), sn.s_ref.into(), u));
        rows.push((tr!("Bezugspunkt N_ref", "Reference cycle count N_ref"), sn.n_ref.into(), ""));
        rows.push((tr!("Schadenssumme D (Miner)", "Cumulative damage D (Miner)"), d.into(), ""));
        rows.push((
            tr!("Ertragbare Wiederholungen 1/D", "Allowable repetitions 1/D"),
            (if d > 0.0 { 1.0 / d } else { f64::INFINITY }).into(),
            "",
        ));
        rows.push((tr!("Schadensäquivalente Schwingbreite", "Damage-equivalent range"), s_eq.into(), u));
        let hours = duration / 3600.0;
        if d > 0.0 && hours > 0.0 {
            rows.push((tr!("Rechnerische Lebensdauer", "Estimated fatigue life"), (hours / d).into(), "h"));
        }
        out.summary.push(tr_fmt!(
            "Schadenssumme D = {} – der Messabschnitt kann rechnerisch {}-mal wiederholt werden.",
            "Cumulative damage D = {} – the recorded load segment can be repeated an estimated {} times.",
            fmt_num(d),
            fmt_num(if d > 0.0 { 1.0 / d } else { f64::INFINITY })
        ));
    }
    out.tables.push(Table::key_values(tr!("Rainflow-Kennwerte", "Rainflow metrics"), rows));
    let mut t = Table::new(
        tr!("Kollektiv (Schwingbreiten-Klassen)", "Load spectrum (cycle range bins)"),
        &[
            &tr_fmt!("Klassenmitte [{u}]", "Bin center [{u}]"),
            tr!("Schwingspiele", "Cycles"),
            tr!("Summenhäufigkeit", "Cumulative count"),
        ],
    );
    for k in 0..n_bins {
        if counts[k] > 0.0 {
            t.push(vec![centers[k].into(), counts[k].into(), cum[k].into()]);
        }
    }
    out.tables.push(t);
    out.summary.insert(
        0,
        tr_fmt!(
            "{} Schwingspiele, größte Schwingbreite {} {u}.",
            "{} cycles, largest range {} {u}.",
            fmt_num(total),
            fmt_num(max_range)
        ),
    );

    out.plots.push(PlotSpec::xy(
        tr_fmt!("Schwingbreiten-Histogramm – {name}", "Cycle range histogram – {name}"),
        tr_fmt!("Schwingbreite [{u}]", "Cycle range [{u}]"),
        tr!("Schwingspiele", "Cycles"),
        vec![Series::line(tr!("Schwingspiele", "Cycles"), centers.clone(), counts.clone()).with_style(SeriesStyle::Bars)],
    ));
    // Lastkollektiv: Schwingbreite über Summenhäufigkeit (log)
    let (cx, cy): (Vec<f64>, Vec<f64>) = cum.iter().zip(&centers).filter(|(c, _)| **c > 0.0).map(|(c, s)| (*c, *s)).unzip();
    out.plots.push(
        PlotSpec::xy(
            tr_fmt!("Lastkollektiv – {name}", "Load spectrum – {name}"),
            tr!("Summenhäufigkeit", "Cumulative count"),
            tr_fmt!("Schwingbreite [{u}]", "Cycle range [{u}]"),
            vec![Series::line(tr!("Kollektiv", "Load spectrum"), cx, cy)],
        )
        .log_x(),
    );

    // Rainflow-Matrix Schwingbreite × Mittelwert
    let nb = 20usize;
    let (mmin, mmax) = cycles
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |a, c| (a.0.min(c.mean), a.1.max(c.mean)));
    if total > 0.0 && mmax > mmin && max_range > 0.0 {
        let mw = (mmax - mmin) / nb as f64;
        let rw = max_range / nb as f64;
        let mut z = vec![vec![0.0; nb]; nb];
        for c in &cycles {
            let i = (((c.range / rw) as usize).min(nb - 1), (((c.mean - mmin) / mw) as usize).min(nb - 1));
            z[i.0][i.1] += c.count;
        }
        out.plots.push(PlotSpec::Heatmap {
            title: tr_fmt!("Rainflow-Matrix – {name}", "Rainflow matrix – {name}"),
            x_label: tr_fmt!("Mittelwert [{u}]", "Mean [{u}]"),
            y_label: tr_fmt!("Schwingbreite [{u}]", "Cycle range [{u}]"),
            z_label: tr!("Schwingspiele", "Cycles").into(),
            x: (0..nb).map(|k| mmin + (k as f64 + 0.5) * mw).collect(),
            y: (0..nb).map(|k| (k as f64 + 0.5) * rw).collect(),
            z,
            log_y: false,
        });
    }
    out.data.push(DataBlock {
        name: tr!("Rainflow-Kollektiv", "Rainflow load spectrum").into(),
        columns: vec![
            (tr_fmt!("Schwingbreite [{u}]", "Cycle range [{u}]"), centers),
            (tr!("Schwingspiele", "Cycles").into(), counts),
            (tr!("Summenhäufigkeit", "Cumulative count").into(), cum),
        ],
        chart: true,
        log_y: false,
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rainflow_reference_label_distinguishes_range_from_amplitude() {
        std::thread::spawn(|| {
            crate::locale::Language::English.set();
            let sig = Signal {
                name: "Load".into(),
                unit: "N".into(),
                values: vec![0.0, 5.0, 0.0],
                fs: 1.0,
                t0: 0.0,
                processing: None,
            };
            let curve = SnCurve {
                slope: 3.0,
                s_ref: 10.0,
                n_ref: 100.0,
                endurance: None,
            };
            let report = rainflow_analysis(&sig, 10, Some(curve));
            assert!(report.tables[0].rows.iter().any(|row| row[0].display() == "Reference range S_ref"));
        })
        .join()
        .unwrap();
    }

    #[test]
    fn rainflow_class_validation_is_localized() {
        let error = edges([1.0, 1.0], 4).unwrap_err();
        assert_eq!(
            error.to_string(),
            tr!(
                "Klassenintervalle benötigen endliche, aufsteigende Grenzen",
                "Each class interval needs finite increasing limits"
            )
        );
    }

    #[test]
    fn classic_rainflow_does_not_count_across_missing_values() {
        let signal = Signal {
            name: "Load".into(),
            unit: "N".into(),
            values: vec![0.0, 5.0, 0.0, f64::NAN, 10.0, 15.0, 10.0],
            fs: 1.0,
            t0: 0.0,
            processing: None,
        };
        let report = rainflow_analysis(&signal, 10, None);
        assert_eq!(report.tables[0].rows[1][1], crate::report::Value::Num(2.0));
        assert_eq!(report.tables[0].rows[3][1], crate::report::Value::Num(5.0));
    }

    #[test]
    fn astm_example() {
        // ASTM E1049-85, Bild 6: Ergebnis 3 (0,5), 4 (1,5), 6 (0,5), 8 (1,0), 9 (0,5)
        let c = rainflow(&[-2.0, 1.0, -3.0, 5.0, -1.0, 3.0, -4.0, 4.0, -2.0]);
        let mut by_range: std::collections::BTreeMap<i64, f64> = Default::default();
        for cy in c {
            *by_range.entry(cy.range as i64).or_default() += cy.count;
        }
        let v: Vec<(i64, f64)> = by_range.into_iter().collect();
        assert_eq!(v, vec![(3, 0.5), (4, 1.5), (6, 0.5), (8, 1.0), (9, 0.5)]);
    }

    #[test]
    fn miner_constant_amplitude() {
        // 10 Vollzyklen mit Schwingbreite 2 bei N(2) = 1000 → D = 0,01 (+ Halbzyklen am Rand)
        let mut x = vec![];
        for _ in 0..10 {
            x.push(-1.0);
            x.push(1.0);
        }
        x.push(-1.0);
        let c = rainflow(&x);
        let total: f64 = c.iter().map(|c| c.count).sum();
        assert!((total - 10.0).abs() < 1e-12, "{total}");
        let sn = SnCurve {
            slope: 5.0,
            s_ref: 2.0,
            n_ref: 1000.0,
            endurance: None,
        };
        assert!((damage(&c, &sn) - 0.01).abs() < 1e-12);
    }

    fn channel(values: &[f64]) -> Channel {
        Channel {
            name: "Kraft".into(),
            unit: "N".into(),
            comment: String::new(),
            values: values.to_vec(),
            x: crate::data::XAxis::Uniform { dx: 1.0, x0: 0.0 },
            x_is_time: true,
            x_unit: "s".into(),
            source_x_unit: "s".into(),
            metadata: Default::default(),
        }
    }

    #[test]
    fn fixed_classes_match_between_runs_and_include_the_final_bound() {
        let settings = MatrixSettings {
            amplitude_bins: 2,
            mean_bins: 2,
            bounds: Some(MatrixBounds {
                amplitude: [0.0, 2.0],
                mean: [-2.0, 2.0],
            }),
            ..Default::default()
        };
        let first = rainflow_matrix(&channel(&[0.0, 4.0, 0.0]), settings).unwrap();
        let second = rainflow_matrix(&channel(&[0.0, 4.0, 0.0, 4.0, 0.0]), settings).unwrap();
        assert_eq!(first.amplitude_edges, [0.0, 1.0, 2.0]);
        assert_eq!(first.mean_edges, [-2.0, 0.0, 2.0]);
        assert_eq!(first.amplitude_edges, second.amplitude_edges);
        assert_eq!(first.mean_edges, second.mean_edges);
        assert_eq!(first.counts, vec![vec![0.0, 0.0], vec![0.0, 1.0]]);
        assert_eq!(second.counts[1][1], 2.0);
        assert_eq!(second.outside, 0.0);
        let export = matrix_cells(&first, "N");
        assert_eq!(export.columns[0].1, [0.0, 0.0, 1.0, 1.0]);
        assert_eq!(export.columns[2].1, [-2.0, 0.0, -2.0, 0.0]);
        assert_eq!(export.columns[4].1, [0.0, 0.0, 0.0, 1.0]);
    }

    #[test]
    fn hysteresis_removes_small_reversals_before_cycle_counting() {
        let recording = channel(&[0.0, 5.0, 4.6, 5.2, 0.0]);
        let plain = rainflow_matrix(&recording, MatrixSettings::default()).unwrap();
        let gated = rainflow_matrix(
            &recording,
            MatrixSettings {
                hysteresis: 1.0,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!((plain.included(), plain.reversals), (2.0, 5));
        assert_eq!((gated.included(), gated.reversals), (1.0, 3));
        assert_eq!(*gated.amplitude_edges.last().unwrap(), 2.6);
        assert!(gated.mean_edges[0] < 2.6 && gated.mean_edges.last().unwrap() > &2.6);
    }

    #[test]
    fn gaps_split_cycles_and_outside_values_do_not_shift_into_visible_bins() {
        let settings = MatrixSettings {
            bounds: Some(MatrixBounds {
                amplitude: [0.0, 2.0],
                mean: [-1.0, 3.0],
            }),
            ..Default::default()
        };
        let missing = rainflow_matrix(&channel(&[0.0, 2.0, f64::NAN, 10.0, 12.0]), settings).unwrap();
        assert_eq!((missing.included(), missing.outside, missing.runs, missing.nonfinite), (0.5, 0.5, 2, 1));

        let mut segments = channel(&[0.0, 2.0, 10.0, 12.0]);
        segments.x = crate::data::XAxis::Explicit(vec![0.0, 1.0, 10.0, 11.0]);
        segments.metadata.segments = vec![
            crate::data::Segment {
                start: 0,
                len: 2,
                ..Default::default()
            },
            crate::data::Segment {
                start: 2,
                len: 2,
                ..Default::default()
            },
        ];
        let mapped = rainflow_matrix(&segments, settings).unwrap();
        assert_eq!((mapped.included(), mapped.outside, mapped.runs), (0.5, 0.5, 2));
    }
}
