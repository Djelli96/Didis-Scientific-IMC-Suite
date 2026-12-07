//! Grundbausteine der Signalverarbeitung (fachneutral).

pub mod correlation;
pub mod cwt;
pub mod fft;
pub mod filter;
pub mod hilbert;
pub mod integrate;
pub mod peaks;
pub mod special;
pub mod spectral;
pub mod window;

/// Entfernt nicht-endliche Werte (NaN/Inf).
pub fn finite(x: &[f64]) -> Vec<f64> {
    x.iter().copied().filter(|v| v.is_finite()).collect()
}

pub fn mean(x: &[f64]) -> f64 {
    if x.is_empty() { f64::NAN } else { x.iter().sum::<f64>() / x.len() as f64 }
}

pub fn rms(x: &[f64]) -> f64 {
    if x.is_empty() {
        f64::NAN
    } else {
        (x.iter().map(|v| v * v).sum::<f64>() / x.len() as f64).sqrt()
    }
}

pub fn max_abs(x: &[f64]) -> f64 {
    x.iter().fold(0.0f64, |m, v| m.max(v.abs()))
}

pub fn min_max(x: &[f64]) -> (f64, f64) {
    x.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), &v| (lo.min(v), hi.max(v)))
}

/// Entfernt den Mittelwert.
pub fn detrend_constant(x: &[f64]) -> Vec<f64> {
    let m = mean(x);
    x.iter().map(|v| v - m).collect()
}

/// Entfernt einen linearen Trend (Least Squares).
pub fn detrend_linear(x: &[f64]) -> Vec<f64> {
    if x.len() < 2 {
        return x.to_vec();
    }
    let (slope, icpt) = linear_fit(x);
    x.iter().enumerate().map(|(i, v)| v - (icpt + slope * i as f64)).collect()
}

/// Lineare Regression über den Index: `(steigung, achsenabschnitt)`.
pub fn linear_fit(y: &[f64]) -> (f64, f64) {
    let n = y.len() as f64;
    if y.len() < 2 {
        return (0.0, y.first().copied().unwrap_or(0.0));
    }
    let mx = (n - 1.0) / 2.0;
    let my = mean(y);
    let mut sxy = 0.0;
    let mut sxx = 0.0;
    for (i, v) in y.iter().enumerate() {
        let dx = i as f64 - mx;
        sxy += dx * (v - my);
        sxx += dx * dx;
    }
    let slope = if sxx > 0.0 { sxy / sxx } else { 0.0 };
    (slope, my - slope * mx)
}

/// Min/Max-Dezimierung für die Darstellung: Spitzen bleiben sichtbar.
pub fn decimate_minmax(x: &[f64], y: &[f64], max_points: usize) -> (Vec<f64>, Vec<f64>) {
    let n = y.len().min(x.len());
    if n <= max_points || max_points < 4 {
        return (x[..n].to_vec(), y[..n].to_vec());
    }
    let buckets = max_points / 2;
    let size = n as f64 / buckets as f64;
    let mut xs = Vec::with_capacity(max_points);
    let mut ys = Vec::with_capacity(max_points);
    for b in 0..buckets {
        let s = (b as f64 * size) as usize;
        let e = (((b + 1) as f64 * size) as usize).min(n);
        if s >= e {
            continue;
        }
        let Some(first) = (s..e).find(|&i| y[i].is_finite() && x[i].is_finite()) else {
            xs.push(x[s]);
            ys.push(f64::NAN);
            continue;
        };
        let (mut imin, mut imax) = (first, first);
        for i in first..e {
            if !y[i].is_finite() || !x[i].is_finite() {
                continue;
            }
            if y[i] < y[imin] {
                imin = i;
            }
            if y[i] > y[imax] {
                imax = i;
            }
        }
        let (a, b2) = if imin <= imax { (imin, imax) } else { (imax, imin) };
        // Preserve gaps around/between extrema instead of drawing a false bridge.
        if (s..a).any(|i| !y[i].is_finite() || !x[i].is_finite()) {
            xs.push(x[s]);
            ys.push(f64::NAN);
        }
        xs.push(x[a]);
        ys.push(y[a]);
        if b2 != a {
            if (a + 1..b2).any(|i| !y[i].is_finite() || !x[i].is_finite()) {
                xs.push(x[b2]);
                ys.push(f64::NAN);
            }
            xs.push(x[b2]);
            ys.push(y[b2]);
        }
        if (b2 + 1..e).any(|i| !y[i].is_finite() || !x[i].is_finite()) {
            xs.push(x[e - 1]);
            ys.push(f64::NAN);
        }
    }
    (xs, ys)
}

/// Lineare Interpolation in einer aufsteigend sortierten Stützstellenfolge.
pub fn interp(xq: f64, xs: &[f64], ys: &[f64]) -> f64 {
    if xs.is_empty() {
        return f64::NAN;
    }
    if xq <= xs[0] {
        return ys[0];
    }
    if xq >= xs[xs.len() - 1] {
        return ys[ys.len() - 1];
    }
    let j = xs.partition_point(|&v| v <= xq);
    let (x0, x1, y0, y1) = (xs[j - 1], xs[j], ys[j - 1], ys[j]);
    if x1 > x0 { y0 + (y1 - y0) * (xq - x0) / (x1 - x0) } else { y0 }
}

#[cfg(test)]
mod display_tests {
    use super::*;
    #[test]
    fn first_missing_sample_does_not_hide_single_sample_current_spike() {
        let x: Vec<_> = (0..10).map(|i| i as f64).collect();
        let (xs, ys) = decimate_minmax(&x, &[f64::NAN, 0.0, 100.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0], 4);
        assert_eq!(xs.len(), ys.len());
        assert!(ys.contains(&100.0));
        assert!(ys.iter().any(|v| v.is_nan()));
    }
}
