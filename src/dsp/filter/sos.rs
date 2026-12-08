//! Filterung mit Second-Order-Sections, inkl. nullphasiger Vorwärts-/Rückwärts-
//! Filterung (`sosfiltfilt`) mit ungerader Randfortsetzung und Anfangszuständen
//! wie in SciPy – vermeidet Einschwingartefakte an den Signalrändern.

use super::design::Sos;

/// Einseitige Filterung (Direktform II transponiert). `zi` wird aktualisiert.
pub fn sosfilt(sos: &[Sos], x: &[f64], zi: &mut [[f64; 2]]) -> Vec<f64> {
    let mut y = x.to_vec();
    for (s, z) in sos.iter().zip(zi.iter_mut()) {
        let (b0, b1, b2, a1, a2) = (s[0], s[1], s[2], s[4], s[5]);
        for v in y.iter_mut() {
            let xin = *v;
            let out = b0 * xin + z[0];
            z[0] = b1 * xin - a1 * out + z[1];
            z[1] = b2 * xin - a2 * out;
            *v = out;
        }
    }
    y
}

/// Stationäre Anfangszustände für einen Einheitssprung (wie `sosfilt_zi`).
pub fn sosfilt_zi(sos: &[Sos]) -> Vec<[f64; 2]> {
    let mut scale = 1.0;
    sos.iter()
        .map(|s| {
            let (b0, b1, b2, a1, a2) = (s[0], s[1], s[2], s[4], s[5]);
            let den = 1.0 + a1 + a2;
            let y = if den.abs() > 1e-300 { (b0 + b1 + b2) / den } else { 0.0 };
            let zi = [scale * (y - b0), scale * (b2 - a2 * y)];
            scale *= y;
            zi
        })
        .collect()
}

/// Nullphasige Filterung (Vorwärts und rückwärts), nur für endliche Eingangswerte.
pub fn sosfiltfilt(sos: &[Sos], x: &[f64]) -> anyhow::Result<Vec<f64>> {
    debug_assert!(
        x.iter().all(|value| value.is_finite()),
        "{}",
        tr!("SOS-Filter braucht endliche Messwerte", "SOS filter requires finite samples")
    );
    let n = x.len();
    let padlen = 3 * (2 * sos.len() + 1);
    anyhow::ensure!(
        n > padlen,
        tr_fmt!(
            "Signal zu kurz für dieses Filter ({n} Werte, mindestens {} nötig)",
            "Signal too short for this filter ({n} samples, at least {} needed)",
            padlen + 1
        )
    );
    // Ungerade Fortsetzung an beiden Rändern
    let mut ext = Vec::with_capacity(n + 2 * padlen);
    for i in (1..=padlen).rev() {
        ext.push(2.0 * x[0] - x[i]);
    }
    ext.extend_from_slice(x);
    for i in 1..=padlen {
        ext.push(2.0 * x[n - 1] - x[n - 1 - i]);
    }
    let zi = sosfilt_zi(sos);
    let mut z: Vec<[f64; 2]> = zi.iter().map(|z| [z[0] * ext[0], z[1] * ext[0]]).collect();
    let mut y = sosfilt(sos, &ext, &mut z);
    y.reverse();
    let mut z: Vec<[f64; 2]> = zi.iter().map(|z| [z[0] * y[0], z[1] * y[0]]).collect();
    let mut y = sosfilt(sos, &y, &mut z);
    y.reverse();
    Ok(y[padlen..padlen + n].to_vec())
}

#[cfg(test)]
mod tests {
    use super::super::design::*;
    use super::*;
    use std::f64::consts::PI;

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic]
    fn zero_phase_filter_rejects_nonfinite_input_in_debug_builds() {
        let sos = design(4, Prototype::Butterworth, Band::Lowpass(50.0), 1000.0).unwrap();
        let mut values = vec![1.0; 50];
        values[15] = f64::NAN;
        let _ = sosfiltfilt(&sos, &values);
    }

    #[test]
    fn lowpass_removes_high_tone_without_phase_shift() {
        let fs = 1000.0;
        let n = 2000;
        let x: Vec<f64> = (0..n)
            .map(|i| {
                let t = i as f64 / fs;
                (2.0 * PI * 5.0 * t).sin() + 0.5 * (2.0 * PI * 200.0 * t).sin()
            })
            .collect();
        let sos = design(4, Prototype::Butterworth, Band::Lowpass(50.0), fs).unwrap();
        let y = sosfiltfilt(&sos, &x).unwrap();
        for (offset, &sample) in y[200..1800].iter().enumerate() {
            let index = 200 + offset;
            let expect = (2.0 * PI * 5.0 * index as f64 / fs).sin();
            assert!((sample - expect).abs() < 0.01, "i={index} y={sample} e={expect}");
        }
    }

    #[test]
    fn constant_passes_lowpass_unchanged() {
        let sos = design(6, Prototype::Butterworth, Band::Lowpass(10.0), 1000.0).unwrap();
        let y = sosfiltfilt(&sos, &vec![3.0; 500]).unwrap();
        assert!(y.iter().all(|v| (v - 3.0).abs() < 1e-9));
    }
}
