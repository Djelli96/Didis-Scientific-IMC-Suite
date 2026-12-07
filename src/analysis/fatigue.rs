//! Betriebsfestigkeit: Rainflow-Zählung nach ASTM E1049-85 (Drei-Punkt-Verfahren),
//! Schwingbreiten-Kollektiv, Rainflow-Matrix und lineare Schadensakkumulation (Miner).
//! Typisch für Dehnungs- (DMS), Kraft-, Spannungs- oder Druckkanäle.

use crate::report::{AnalysisOutput, DataBlock, PlotSpec, Series, SeriesStyle, Table, fmt_num};

use super::Signal;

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
    let mut stack: Vec<f64> = Vec::new();
    let mut cycles = Vec::new();
    for p in turning_points(x) {
        stack.push(p);
        while stack.len() >= 3 {
            let n = stack.len();
            let xr = (stack[n - 1] - stack[n - 2]).abs();
            let yr = (stack[n - 2] - stack[n - 3]).abs();
            if xr < yr {
                break;
            }
            let mean = (stack[n - 2] + stack[n - 3]) / 2.0;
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
            mean: (w[1] + w[0]) / 2.0,
            count: 0.5,
        });
    }
    cycles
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
    let cycles = rainflow(&sig.values);
    let u = sig.unit.as_str();
    let n_bins = n_bins.clamp(4, 200);
    let total: f64 = cycles.iter().map(|c| c.count).sum();
    let max_range = cycles.iter().map(|c| c.range).fold(0.0, f64::max);
    let mut out = AnalysisOutput::new(
        tr!("Betriebsfestigkeit", "Fatigue"),
        tr!("Rainflow-Zählung (ASTM E1049)", "Rainflow counting (ASTM E1049)"),
        sig.label(),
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
        (tr!("Umkehrpunkte", "Reversals"), turning_points(&sig.values).len().into(), ""),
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
        rows.push((tr!("Bezugspunkt S_ref", "Reference amplitude S_ref"), sn.s_ref.into(), u));
        rows.push((tr!("Bezugspunkt N_ref", "Reference cycle count N_ref"), sn.n_ref.into(), ""));
        rows.push((tr!("Schadenssumme D (Miner)", "Cumulative damage D (Miner)"), d.into(), ""));
        rows.push((
            tr!("Ertragbare Wiederholungen 1/D", "Allowable repetitions 1/D"),
            (if d > 0.0 { 1.0 / d } else { f64::INFINITY }).into(),
            "",
        ));
        rows.push((tr!("Schadensäquivalente Schwingbreite", "Damage-equivalent range"), s_eq.into(), u));
        let hours = sig.duration() / 3600.0;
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
        tr_fmt!("Schwingbreiten-Histogramm – {}", "Cycle range histogram – {}", sig.name),
        tr_fmt!("Schwingbreite [{u}]", "Cycle range [{u}]"),
        tr!("Schwingspiele", "Cycles"),
        vec![Series::line(tr!("Schwingspiele", "Cycles"), centers.clone(), counts.clone()).with_style(SeriesStyle::Bars)],
    ));
    // Lastkollektiv: Schwingbreite über Summenhäufigkeit (log)
    let (cx, cy): (Vec<f64>, Vec<f64>) = cum.iter().zip(&centers).filter(|(c, _)| **c > 0.0).map(|(c, s)| (*c, *s)).unzip();
    out.plots.push(
        PlotSpec::xy(
            tr_fmt!("Lastkollektiv – {}", "Load spectrum – {}", sig.name),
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
            title: tr_fmt!("Rainflow-Matrix – {}", "Rainflow matrix – {}", sig.name),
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
}
