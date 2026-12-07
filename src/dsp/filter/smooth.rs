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

/// Gleitender Mittelwert (zentriert, Ränder mit verkürztem Fenster).
pub fn moving_average(x: &[f64], window: usize) -> Vec<f64> {
    let n = x.len();
    if window <= 1 || n == 0 {
        return x.to_vec();
    }
    let half = window / 2;
    let mut prefix = vec![0.0; n + 1];
    for i in 0..n {
        prefix[i + 1] = prefix[i] + x[i];
    }
    (0..n)
        .map(|i| {
            let a = i.saturating_sub(half);
            let b = (i + window - half).min(n);
            (prefix[b] - prefix[a]) / (b - a) as f64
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
        for r in 0..m {
            for cc in 0..m {
                ata[r][cc] += tv.powi((r + cc) as i32);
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
