//! Integration und Differentiation von Zeitsignalen.
//!
//! Für Schwingungen (Beschleunigung → Geschwindigkeit → Weg) wird im Frequenzbereich
//! integriert (Division durch jω) mit Hochpass-Grenze, um die Drift der
//! Zeitbereichsintegration (Offset wird zur Rampe) zu vermeiden.

use std::f64::consts::PI;

use super::fft::{C64, irfft, rfft, rfftfreq};

/// Integration im Frequenzbereich mit Bandbegrenzung `[f_low, f_high]`.
/// Ergebnis ist mittelwertfrei.
pub fn integrate_frequency_domain(x: &[f64], fs: f64, f_low: f64, f_high: f64) -> Vec<f64> {
    let n = x.len();
    if n < 4 {
        return vec![0.0; n];
    }
    // Nur Mittelwert entfernen: ein linearer Fit würde bei Schwingungen echte
    // Signalanteile abziehen; langsame Drift übernimmt die untere Bandgrenze.
    let xd = super::detrend_constant(x);
    // Fenster an den Rändern (Tukey 5 %) gegen Leckeffekte
    let taper = (n as f64 * 0.05) as usize;
    let mut xw = xd.clone();
    for i in 0..taper {
        let w = 0.5 - 0.5 * (PI * i as f64 / taper as f64).cos();
        xw[i] *= w;
        xw[n - 1 - i] *= w;
    }
    let spec = rfft(&xw);
    let freq = rfftfreq(n, fs);
    let out: Vec<C64> = spec
        .iter()
        .zip(&freq)
        .map(|(v, &f)| {
            if f < f_low || f > f_high || f == 0.0 {
                C64::new(0.0, 0.0)
            } else {
                v / C64::new(0.0, 2.0 * PI * f)
            }
        })
        .collect();
    irfft(&out, n)
}

/// Eingeschwungener Teil eines mit [`integrate_frequency_domain`] integrierten Signals:
/// ohne die Ränder (je 5 %), die durch das Tukey-Fenster gedämpft sind. Kennwerte wie
/// Effektiv- und Spitzenwert sollen nur hier berechnet werden.
pub fn steady_slice(x: &[f64]) -> &[f64] {
    let n = x.len();
    let m = (n as f64 * 0.05).ceil() as usize;
    if n > 2 * m + 2 { &x[m..n - m] } else { x }
}

/// Kumulative Trapezintegration im Zeitbereich (z. B. Energie aus Leistung).
/// Alle Eingangswerte müssen endlich sein; Messlücken vorab separat behandeln.
pub fn cumtrapz(x: &[f64], dt: f64) -> Vec<f64> {
    debug_assert!(
        x.iter().all(|value| value.is_finite()),
        "{}",
        tr!("Trapezintegration braucht endliche Messwerte", "Trapezoid integration requires finite samples")
    );
    let mut out = Vec::with_capacity(x.len());
    let mut acc = 0.0;
    out.push(0.0);
    for w in x.windows(2) {
        acc += 0.5 * (w[0] + w[1]) * dt;
        out.push(acc);
    }
    out.truncate(x.len());
    out
}

/// Zentrale Differenz (Ränder einseitig).
pub fn derivative(x: &[f64], dt: f64) -> Vec<f64> {
    let n = x.len();
    if n < 2 {
        return vec![0.0; n];
    }
    (0..n)
        .map(|i| {
            if i == 0 {
                (x[1] - x[0]) / dt
            } else if i == n - 1 {
                (x[n - 1] - x[n - 2]) / dt
            } else {
                (x[i + 1] - x[i - 1]) / (2.0 * dt)
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic]
    fn cumulative_trapezoid_rejects_nonfinite_input_in_debug_builds() {
        let _ = cumtrapz(&[0.0, f64::NAN, 1.0], 0.1);
    }

    #[test]
    fn integrate_sine() {
        // a = A sin(ωt)  →  v = -A/ω cos(ωt)
        let fs = 2000.0;
        let f = 20.0;
        let w = 2.0 * PI * f;
        let n = 4000;
        let a: Vec<f64> = (0..n).map(|i| 10.0 * (w * i as f64 / fs).sin()).collect();
        let v = integrate_frequency_domain(&a, fs, 2.0, 500.0);
        for (offset, &sample) in v[1000..3000].iter().enumerate() {
            let index = 1000 + offset;
            let expect = -10.0 / w * (w * index as f64 / fs).cos();
            assert!((sample - expect).abs() < 0.002, "i={index}: {sample} vs {expect}");
        }
    }
}
