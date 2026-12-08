//! Ausreißer-/Anomalieerkennung auf den Amplitudenwerten.
//!
//! Verfahren: Z-Score, robuster Z-Score (MAD/Hampel), Tukey-IQR, Isolation Forest,
//! DBSCAN und Local Outlier Factor – alle für eindimensionale Daten exakt bzw. in
//! O(N log N) implementiert. Die One-Class-SVM der alten Version entfällt: Sie
//! braucht für N Werte eine N×N-Kernelmatrix (bei 1 Mio. Werten unbenutzbar) und
//! liefert auf 1-D-Amplituden nichts, was der robuste Z-Score nicht ebenso zeigt.

use crate::dsp::special::{percentile_sorted, sorted_copy};
use crate::report::{AnalysisOutput, PlotSpec, Series, SeriesStyle, Table, Value};

use super::{Signal, time_series_plot};

pub fn zscore(x: &[f64], limit: f64) -> Vec<usize> {
    let n = x.len() as f64;
    if n < 2.0 {
        return vec![];
    }
    let m = x.iter().sum::<f64>() / n;
    let sd = (x.iter().map(|v| (v - m).powi(2)).sum::<f64>() / n).sqrt();
    if sd == 0.0 {
        return vec![];
    }
    (0..x.len()).filter(|&i| ((x[i] - m) / sd).abs() > limit).collect()
}

/// Robuster Z-Score: (x - Median) / (1,4826 · MAD) – unempfindlich gegen die Ausreißer selbst.
pub fn robust_zscore(x: &[f64], limit: f64) -> Vec<usize> {
    let s = sorted_copy(x);
    let med = percentile_sorted(&s, 50.0);
    let dev = sorted_copy(&x.iter().map(|v| (v - med).abs()).collect::<Vec<_>>());
    let mad = percentile_sorted(&dev, 50.0) * 1.4826;
    if mad == 0.0 {
        return vec![];
    }
    (0..x.len()).filter(|&i| ((x[i] - med) / mad).abs() > limit).collect()
}

pub fn iqr(x: &[f64], k: f64) -> Vec<usize> {
    let s = sorted_copy(x);
    let (q1, q3) = (percentile_sorted(&s, 25.0), percentile_sorted(&s, 75.0));
    let (lo, hi) = (q1 - k * (q3 - q1), q3 + k * (q3 - q1));
    (0..x.len()).filter(|&i| x[i] < lo || x[i] > hi).collect()
}

/// Einfacher deterministischer Zufallsgenerator (xorshift64*), damit Ergebnisse
/// reproduzierbar sind.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545F4914F6CDD1D)
    }
    fn uniform(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
}

fn c_factor(n: f64) -> f64 {
    if n <= 1.0 {
        0.0
    } else {
        2.0 * ((n - 1.0).ln() + std::f64::consts::EULER_GAMMA) - 2.0 * (n - 1.0) / n
    }
}

/// Isolation Forest (Liu et al. 2008), 100 Bäume, Teilstichprobe 256.
pub fn isolation_forest(x: &[f64], contamination: f64) -> Vec<usize> {
    let n = x.len();
    if n < 10 {
        return vec![];
    }
    let mut rng = Rng(0x9E3779B97F4A7C15);
    let psi = n.min(256);
    let max_depth = (psi as f64).log2().ceil() as usize;
    // Baum als Knoten-Arena: Split(Schwelle, links, rechts) oder Blatt(Größe)
    enum Node {
        Split(f64, usize, usize),
        Leaf(usize),
    }
    fn build(s: &[f64], depth: usize, max_depth: usize, rng: &mut Rng, nodes: &mut Vec<Node>) -> usize {
        let id = nodes.len();
        if s.len() <= 1 || depth >= max_depth || s[0] == s[s.len() - 1] {
            nodes.push(Node::Leaf(s.len()));
            return id;
        }
        let split = s[0] + rng.uniform() * (s[s.len() - 1] - s[0]);
        nodes.push(Node::Leaf(0)); // Platzhalter
        let mid = s.partition_point(|v| *v < split);
        let l = build(&s[..mid], depth + 1, max_depth, rng, nodes);
        let r = build(&s[mid..], depth + 1, max_depth, rng, nodes);
        nodes[id] = Node::Split(split, l, r);
        id
    }
    let trees: Vec<Vec<Node>> = (0..100)
        .map(|_| {
            let mut s: Vec<f64> = (0..psi).map(|_| x[(rng.next() % n as u64) as usize]).collect();
            s.sort_by(|a, b| a.total_cmp(b));
            let mut nodes = Vec::new();
            build(&s, 0, max_depth, &mut rng, &mut nodes);
            nodes
        })
        .collect();
    let path_len = |v: f64, tree: &[Node]| -> f64 {
        let (mut id, mut depth) = (0usize, 0.0);
        loop {
            match tree[id] {
                Node::Split(split, l, r) => {
                    id = if v < split { l } else { r };
                    depth += 1.0;
                }
                Node::Leaf(size) => return depth + c_factor(size as f64),
            }
        }
    };
    let cn = c_factor(psi as f64);
    let scores: Vec<f64> = x
        .iter()
        .map(|&v| {
            let mean_h = trees.iter().map(|t| path_len(v, t)).sum::<f64>() / trees.len() as f64;
            2f64.powf(-mean_h / cn)
        })
        .collect();
    top_fraction(&scores, contamination)
}

/// DBSCAN auf standardisierten Werten (1-D exakt über Sortierung).
pub fn dbscan(x: &[f64], eps: f64, min_samples: usize) -> Vec<usize> {
    let n = x.len();
    if n < 2 {
        return vec![];
    }
    let m = x.iter().sum::<f64>() / n as f64;
    let sd = (x.iter().map(|v| (v - m).powi(2)).sum::<f64>() / n as f64).sqrt().max(1e-300);
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| x[a].total_cmp(&x[b]));
    let z: Vec<f64> = order.iter().map(|&i| (x[i] - m) / sd).collect();
    // Nachbarn im Radius eps (inkl. selbst) per Zwei-Zeiger-Verfahren
    let mut core = vec![false; n];
    let (mut lo, mut hi) = (0usize, 0usize);
    for i in 0..n {
        while z[i] - z[lo] > eps {
            lo += 1;
        }
        while hi + 1 < n && z[hi + 1] - z[i] <= eps {
            hi += 1;
        }
        core[i] = hi - lo + 1 >= min_samples;
    }
    let core_vals: Vec<f64> = (0..n).filter(|&i| core[i]).map(|i| z[i]).collect();
    let mut out: Vec<usize> = (0..n)
        .filter(|&i| {
            if core[i] {
                return false;
            }
            let p = core_vals.partition_point(|v| *v < z[i]);
            let near = [p.checked_sub(1), Some(p)]
                .iter()
                .flatten()
                .filter_map(|&k| core_vals.get(k))
                .any(|c| (c - z[i]).abs() <= eps);
            !near
        })
        .map(|i| order[i])
        .collect();
    out.sort_unstable();
    out
}

/// Local Outlier Factor (k Nachbarn, 1-D exakt).
pub fn lof(x: &[f64], k: usize, contamination: f64) -> Vec<usize> {
    let n = x.len();
    let k = k.min(n.saturating_sub(1));
    if k < 2 {
        return vec![];
    }
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| x[a].total_cmp(&x[b]));
    let z: Vec<f64> = order.iter().map(|&i| x[i]).collect();
    // k nächste Nachbarn in der sortierten Folge (zusammenhängendes Fenster)
    let knn: Vec<Vec<usize>> = (0..n)
        .map(|i| {
            let (mut l, mut r) = (i, i);
            let mut nb = Vec::with_capacity(k);
            while nb.len() < k {
                let dl = if l > 0 { z[i] - z[l - 1] } else { f64::INFINITY };
                let dr = if r + 1 < n { z[r + 1] - z[i] } else { f64::INFINITY };
                if dl <= dr {
                    l -= 1;
                    nb.push(l);
                } else {
                    r += 1;
                    nb.push(r);
                }
            }
            nb
        })
        .collect();
    let kdist: Vec<f64> = (0..n).map(|i| knn[i].iter().map(|&j| (z[j] - z[i]).abs()).fold(0.0, f64::max)).collect();
    let lrd: Vec<f64> = (0..n)
        .map(|i| {
            let reach: f64 = knn[i].iter().map(|&j| kdist[j].max((z[j] - z[i]).abs())).sum::<f64>() / k as f64;
            1.0 / (reach + 1e-10)
        })
        .collect();
    let mut scores = vec![0.0; n];
    for i in 0..n {
        let s = knn[i].iter().map(|&j| lrd[j]).sum::<f64>() / k as f64 / lrd[i];
        scores[order[i]] = s;
    }
    top_fraction(&scores, contamination)
}

fn top_fraction(scores: &[f64], contamination: f64) -> Vec<usize> {
    let mut ranked = crate::dsp::finite(scores);
    let n = ranked.len();
    let k = ((n as f64 * contamination).round() as usize).min(n);
    if k == 0 {
        return vec![];
    }
    let (_, threshold, _) = ranked.select_nth_unstable_by(k - 1, |a, b| b.total_cmp(a));
    let threshold = *threshold;
    let (lower, upper, _) = ranked.select_nth_unstable_by(n / 2, f64::total_cmp);
    let median = if n.is_multiple_of(2) {
        upper.midpoint(lower.iter().copied().max_by(f64::total_cmp).unwrap_or(*upper))
    } else {
        *upper
    };
    let flagged = scores.iter().map(|score| score.is_finite() && *score >= threshold && *score > median);
    flagged.enumerate().filter_map(|(index, is_outlier)| is_outlier.then_some(index)).collect()
}

pub fn anomaly_analysis(sig: &Signal, contamination: f64) -> AnalysisOutput {
    let x = &sig.values;
    // Rechenintensive Verfahren auf maximal 200 000 Werten (gleichmäßige Stichprobe)
    let step = (x.len() / 200_000).max(1);
    let sample: Vec<f64> = x.iter().step_by(step).copied().collect();
    let map = |v: Vec<usize>| v.into_iter().map(|i| i * step).collect::<Vec<_>>();
    let methods: Vec<(&str, Vec<usize>, bool)> = vec![
        (tr!("Z-Score (|z| > 3)", "Z-score (|z| > 3)"), zscore(x, 3.0), false),
        (
            tr!("Robuster Z-Score (MAD, > 3,5)", "Robust z-score (MAD, > 3.5)"),
            robust_zscore(x, 3.5),
            false,
        ),
        (tr!("Tukey IQR (1,5)", "Tukey IQR (1.5)"), iqr(x, 1.5), false),
        ("Isolation Forest", map(isolation_forest(&sample, contamination)), step > 1),
        (
            tr!("DBSCAN (ε = 0,5σ, min. 5)", "DBSCAN (ε = 0.5σ, min. 5)"),
            map(dbscan(&sample, 0.5, 5)),
            step > 1,
        ),
        ("Local Outlier Factor (k = 20)", map(lof(&sample, 20, contamination)), step > 1),
    ];
    let mut out = AnalysisOutput::new(
        tr!("Signalqualität", "Signal quality"),
        tr!("Ausreißer- und Anomalieerkennung", "Outlier and anomaly detection"),
        sig.label(),
    );
    let mut t = Table::new(
        tr!("Verfahren", "Method"),
        &[
            tr!("Methode", "Method"),
            tr!("Anzahl Ausreißer", "Number of outliers"),
            tr!("Anteil [%]", "Share [%]"),
            tr!("Basis", "Data used"),
        ],
    );
    for (name, idx, sampled) in &methods {
        let base = if *sampled { sample.len() } else { x.len() };
        t.push(vec![
            Value::Text(name.to_string()),
            idx.len().into(),
            Value::Num(100.0 * idx.len() as f64 / base as f64),
            Value::Text(if *sampled {
                tr_fmt!("Stichprobe jeder {step}. Wert", "Every {step} samples")
            } else {
                tr!("alle Werte", "All samples").into()
            }),
        ]);
    }
    out.tables.push(t.with_note(tr_fmt!(
        "Isolation Forest und LOF verwenden {:.1} % als Zielanteil. Gleichstände bleiben zusammen; Werte am oder unter dem Median werden nicht markiert.",
        "Isolation Forest and LOF target {:.1}%. Ties stay together; scores at or below the median are not flagged.",
        contamination * 100.0
    )));
    let robust = &methods[1].1;
    let t0 = sig.t0;
    let px: Vec<f64> = robust.iter().take(5000).map(|&i| t0 + i as f64 / sig.fs).collect();
    let py: Vec<f64> = robust.iter().take(5000).map(|&i| x[i]).collect();
    out.plots.push(PlotSpec::xy(
        tr_fmt!("Ausreißer (robuster Z-Score) – {}", "Outliers (robust z-score) – {}", sig.name),
        tr!("Zeit [s]", "Time [s]"),
        sig.y_label(),
        vec![
            time_series_plot(sig, 4000),
            Series::line(tr!("Ausreißer", "Outliers"), px, py).with_style(SeriesStyle::Points),
        ],
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() -> Vec<f64> {
        let mut v: Vec<f64> = (0..500).map(|i| ((i * 37 % 101) as f64 / 101.0) - 0.5).collect();
        v[100] = 15.0;
        v[300] = -12.0;
        v
    }

    #[test]
    fn detectors_find_injected_outliers() {
        let x = data();
        assert_eq!(robust_zscore(&x, 3.5), vec![100, 300]);
        assert_eq!(iqr(&x, 1.5), vec![100, 300]);
        assert_eq!(dbscan(&x, 0.5, 5), vec![100, 300]);
        let lo = lof(&x, 20, 0.004);
        assert_eq!(lo, vec![100, 300]);
        let isf = isolation_forest(&x, 0.004);
        assert_eq!(isf, vec![100, 300]);
    }
    #[test]
    fn outlier_threshold_keeps_ties_and_rejects_constant_scores() {
        assert!(lof(&[0.0; 1000], 20, 0.01).is_empty());
        assert_eq!(top_fraction(&[0.0, 0.0, 0.0, 3.0, 3.0], 0.2), [3, 4]);
    }
}
