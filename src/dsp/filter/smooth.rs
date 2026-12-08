//! Glättungsfilter: Median, Savitzky-Golay, gleitender Mittelwert.

use anyhow::{Result, ensure};

/// Medianfilter mit gespiegelten Rändern (die alte Version füllte mit Nullen auf,
/// was die ersten/letzten Werte Richtung 0 verfälschte).
pub fn median(x: &[f64], kernel: usize) -> Result<Vec<f64>> {
    ensure!(kernel >= 1, tr!("Kernelgröße muss ≥ 1 sein", "Kernel size must be ≥ 1"));
    let k = if kernel.is_multiple_of(2) { kernel + 1 } else { kernel };
    let half = k / 2;
    let n = x.len();
    ensure!(n > half, tr!("Signal kürzer als der Kernel", "Signal is shorter than the kernel"));
    let at = |i: isize| -> f64 {
        let idx = if i < 0 {
            (-i) as usize
        } else if i as usize >= n {
            2 * (n - 1) - i as usize
        } else {
            i as usize
        };
        x[idx.min(n - 1)]
    };
    let mut win = vec![0.0; k];
    Ok((0..n)
        .map(|i| {
            for (j, w) in win.iter_mut().enumerate() {
                *w = at(i as isize + j as isize - half as isize);
            }
            win.sort_by(|a, b| a.total_cmp(b));
            win[half]
        })
        .collect())
}

/// Gleitender Mittelwert über endliche Werte (zentriert, an den Rändern verkürzt).
pub fn moving_average(x: &[f64], window: usize) -> Vec<f64> {
    let n = x.len();
    let window = window.max(1);
    let half = window / 2;
    let mut sum = 0.0;
    let mut compensation = 0.0;
    let mut count = 0;
    let (mut left, mut right) = (0, 0);
    let add = |value: f64, sum: &mut f64, compensation: &mut f64| {
        let corrected = value - *compensation;
        let next = *sum + corrected;
        *compensation = (next - *sum) - corrected;
        *sum = next;
    };
    // Scale only if pathological magnitudes could overflow the running sum.
    let capacity = window.min(n).max(1) as f64;
    let scale = if x.iter().any(|value| value.is_finite() && value.abs() > f64::MAX / (2.0 * capacity)) {
        capacity
    } else {
        1.0
    };
    (0..n)
        .map(|i| {
            let start = i.saturating_sub(half);
            let end = i.saturating_add(window - half).min(n);
            for value in x[left..start].iter().copied().filter(|value| value.is_finite()) {
                add(-value / scale, &mut sum, &mut compensation);
                count -= 1;
            }
            if count == 0 {
                sum = 0.0;
                compensation = 0.0;
            }
            for value in x[right..end].iter().copied().filter(|value| value.is_finite()) {
                add(value / scale, &mut sum, &mut compensation);
                count += 1;
            }
            (left, right) = (start, end);
            if count == 0 {
                f64::NAN
            } else {
                (sum / count as f64 * scale).clamp(-f64::MAX, f64::MAX)
            }
        })
        .collect()
}

/// Savitzky-Golay-Filter (Modus „interp“ wie SciPy: Ränder über Polynom-Fit).
pub fn savitzky_golay(x: &[f64], window: usize, poly: usize) -> Result<Vec<f64>> {
    let w = if window.is_multiple_of(2) { window + 1 } else { window };
    ensure!(
        poly < w,
        tr_fmt!(
            "Polynomordnung ({poly}) muss kleiner als die Fensterlänge ({w}) sein",
            "Polynomial order ({poly}) must be less than the window length ({w})"
        )
    );
    let n = x.len();
    ensure!(
        n >= w,
        tr_fmt!(
            "Signal ({n} Werte) kürzer als das Fenster ({w})",
            "Signal ({n} samples) is shorter than the window ({w})"
        )
    );
    let half = (w / 2) as isize;

    // Koeffizienten für die Mitte: erste Zeile der Pseudoinversen der Vandermonde-Matrix
    let positions: Vec<f64> = (-half..=half).map(|v| v as f64).collect();
    let coeffs = fit_weights(&positions, poly, 0.0)?;
    let mut y = vec![0.0; n];
    for i in half as usize..n - half as usize {
        y[i] = coeffs.iter().enumerate().map(|(j, c)| c * x[i + j - half as usize]).sum();
    }
    // Ränder: Polynom an die ersten/letzten w Werte anpassen und auswerten
    let local: Vec<f64> = (0..w).map(|v| v as f64).collect();
    for i in 0..half as usize {
        let wts = fit_weights(&local, poly, i as f64)?;
        y[i] = wts.iter().zip(&x[..w]).map(|(a, b)| a * b).sum();
        let wts_end = fit_weights(&local, poly, (w - 1 - i) as f64)?;
        y[n - 1 - i] = wts_end.iter().zip(&x[n - w..]).map(|(a, b)| a * b).sum();
    }
    Ok(y)
}

/// Gewichte w, sodass `Σ w_j y_j` = Wert des LS-Polynoms (Ordnung `poly`) an Stelle `at`.
fn fit_weights(pos: &[f64], poly: usize, at: f64) -> Result<Vec<f64>> {
    // Skalierung auf [-1, 1] für numerische Stabilität
    let c = (pos[0] + pos[pos.len() - 1]) / 2.0;
    let s = ((pos[pos.len() - 1] - pos[0]) / 2.0).max(1.0);
    let t: Vec<f64> = pos.iter().map(|p| (p - c) / s).collect();
    let ta = (at - c) / s;
    let m = poly + 1;
    // Normalengleichungen: (AᵀA) β = Aᵀ  → Gewichte = v(at)ᵀ (AᵀA)⁻¹ Aᵀ
    let mut ata = vec![vec![0.0; m]; m];
    for &tv in &t {
        for (r, row) in ata.iter_mut().enumerate() {
            for (cc, value) in row.iter_mut().enumerate() {
                *value += tv.powi((r + cc) as i32);
            }
        }
    }
    let v: Vec<f64> = (0..m).map(|k| ta.powi(k as i32)).collect();
    let u = super::super::special::solve(ata, v)?; // (AᵀA)⁻¹ v (symmetrisch)
    Ok(t.iter().map(|&tv| (0..m).map(|k| u[k] * tv.powi(k as i32)).sum()).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moving_average_ignores_only_nonfinite_samples_in_each_window() {
        assert_eq!(moving_average(&[1.0, 2.0, f64::NAN, 4.0, 5.0, 6.0], 3), [1.5, 1.5, 3.0, 4.5, 5.0, 5.5]);
        let average = moving_average(&[f64::NAN, f64::INFINITY, f64::NAN, 4.0, 5.0], 3);
        assert!(average[..2].iter().all(|value| value.is_nan()));
        assert_eq!(&average[2..], &[4.0, 4.5, 4.5]);
    }

    #[test]
    fn moving_average_keeps_small_variations_on_large_offset() {
        let values: Vec<_> = (0..1_000_000).map(|i| 1e9 + (i % 2) as f64 * 0.25).collect();
        let average = moving_average(&values, 4096);
        assert!(average[2048..=997_952].iter().all(|value| (value - (1e9 + 0.125)).abs() <= 1e-6));
    }

    #[test]
    fn savgol_preserves_polynomial() {
        let x: Vec<f64> = (0..50).map(|i| 0.5 * (i as f64).powi(2) - 3.0 * i as f64 + 1.0).collect();
        let y = savitzky_golay(&x, 11, 3).unwrap();
        for (a, b) in x.iter().zip(&y) {
            assert!((a - b).abs() < 1e-6, "{a} vs {b}");
        }
    }

    #[test]
    fn median_removes_spike() {
        let mut x = vec![1.0; 20];
        x[10] = 100.0;
        let y = median(&x, 5).unwrap();
        assert!(y.iter().all(|v| *v == 1.0));
    }
}
