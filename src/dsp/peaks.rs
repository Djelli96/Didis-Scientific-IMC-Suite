//! Peak-Erkennung wie `scipy.signal.find_peaks`, inkl. Prominenz und Breite.

#[derive(Clone, Debug, Default)]
pub struct PeakOptions {
    pub height: Option<f64>,
    /// Mindestabstand in Samples
    pub distance: Option<usize>,
    pub prominence: Option<f64>,
}

#[derive(Clone, Debug, Default)]
pub struct Peak {
    pub index: usize,
    pub height: f64,
    pub prominence: f64,
    /// Breite auf halber Prominenz (Samples, interpoliert)
    pub width: f64,
    pub left_ips: f64,
    pub right_ips: f64,
}

/// Lokale Maxima (bei Plateaus die Mitte), gefiltert nach Höhe/Abstand/Prominenz.
pub fn find_peaks(x: &[f64], opt: &PeakOptions) -> Vec<Peak> {
    let n = x.len();
    let mut idx = Vec::new();
    let mut i = 1;
    while i + 1 < n {
        if x[i - 1] < x[i] {
            let mut ahead = i + 1;
            while ahead + 1 < n && x[ahead] == x[i] {
                ahead += 1;
            }
            if x[ahead] < x[i] {
                idx.push((i + ahead - 1) / 2);
                i = ahead;
            }
        }
        i += 1;
    }
    if let Some(h) = opt.height {
        idx.retain(|&k| x[k] >= h);
    }
    if let Some(d) = opt.distance.filter(|&d| d > 1) {
        // Höchste Peaks zuerst behalten
        let mut order: Vec<usize> = (0..idx.len()).collect();
        order.sort_by(|&a, &b| x[idx[b]].total_cmp(&x[idx[a]]));
        let mut keep = vec![true; idx.len()];
        for &o in &order {
            if !keep[o] {
                continue;
            }
            let mut j = o;
            while j > 0 && idx[o] - idx[j - 1] < d {
                j -= 1;
                keep[j] = false;
            }
            let mut j = o + 1;
            while j < idx.len() && idx[j] - idx[o] < d {
                keep[j] = false;
                j += 1;
            }
        }
        idx = idx.into_iter().zip(keep).filter(|(_, k)| *k).map(|(v, _)| v).collect();
    }
    let mut peaks: Vec<Peak> = idx
        .into_iter()
        .map(|k| {
            let (prom, lb, rb) = prominence(x, k);
            let (w, l, r) = width(x, k, prom, lb, rb, 0.5);
            Peak {
                index: k,
                height: x[k],
                prominence: prom,
                width: w,
                left_ips: l,
                right_ips: r,
            }
        })
        .collect();
    if let Some(p) = opt.prominence {
        peaks.retain(|pk| pk.prominence >= p);
    }
    peaks
}

/// Prominenz und Basen eines Peaks.
fn prominence(x: &[f64], k: usize) -> (f64, usize, usize) {
    let h = x[k];
    let mut i = k;
    let mut left_min = h;
    let mut lb = k;
    while i > 0 {
        i -= 1;
        if x[i] > h {
            break;
        }
        if x[i] < left_min {
            left_min = x[i];
            lb = i;
        }
    }
    let mut i = k;
    let mut right_min = h;
    let mut rb = k;
    while i + 1 < x.len() {
        i += 1;
        if x[i] > h {
            break;
        }
        if x[i] < right_min {
            right_min = x[i];
            rb = i;
        }
    }
    (h - left_min.max(right_min), lb, rb)
}

/// Breite auf `rel_height` der Prominenz (wie `peak_widths`).
fn width(x: &[f64], k: usize, prom: f64, lb: usize, rb: usize, rel: f64) -> (f64, f64, f64) {
    let hline = x[k] - prom * rel;
    let mut i = k;
    while i > lb && x[i] > hline {
        i -= 1;
    }
    let left = if x[i] < hline && i < k {
        i as f64 + (hline - x[i]) / (x[i + 1] - x[i])
    } else {
        i as f64
    };
    let mut j = k;
    while j < rb && x[j] > hline {
        j += 1;
    }
    let right = if x[j] < hline && j > k {
        j as f64 - (hline - x[j]) / (x[j - 1] - x[j])
    } else {
        j as f64
    };
    (right - left, left, right)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simple_peaks() {
        let x = [0.0, 1.0, 0.0, 2.0, 2.0, 0.0, 3.0, 1.0];
        let p = find_peaks(&x, &PeakOptions::default());
        let idx: Vec<usize> = p.iter().map(|p| p.index).collect();
        assert_eq!(idx, [1, 3, 6]);
        // rechte Basis ist 1.0 (Signalende) → Prominenz 3 - 1 = 2 (wie SciPy)
        assert_eq!(p[2].prominence, 2.0);
        assert!((p[0].width - 1.0).abs() < 1e-12);
    }

    #[test]
    fn distance_keeps_highest() {
        let x = [0.0, 1.0, 0.0, 2.0, 0.0, 1.5, 0.0];
        let p = find_peaks(
            &x,
            &PeakOptions {
                distance: Some(3),
                ..Default::default()
            },
        );
        let idx: Vec<usize> = p.iter().map(|p| p.index).collect();
        assert_eq!(idx, [3]);
    }
}
