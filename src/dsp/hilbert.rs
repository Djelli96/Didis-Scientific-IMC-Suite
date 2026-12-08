//! Analytisches Signal und Hüllkurve (Hilbert-Transformation über FFT).

use super::fft::{C64, fft, ifft};

pub fn analytic(x: &[f64]) -> Vec<C64> {
    let n = x.len();
    if n == 0 {
        return vec![];
    }
    let mut spec = fft(&x.iter().map(|&v| C64::new(v, 0.0)).collect::<Vec<_>>());
    // h: 1 für DC (und Nyquist), 2 für positive, 0 für negative Frequenzen
    for (k, v) in spec.iter_mut().enumerate() {
        let h = if k == 0 || (n.is_multiple_of(2) && k == n / 2) {
            1.0
        } else if k < n.div_ceil(2) {
            2.0
        } else {
            0.0
        };
        *v *= h;
    }
    ifft(&spec)
}

/// Hüllkurve `|x + j·H{x}|`.
pub fn envelope(x: &[f64]) -> Vec<f64> {
    analytic(x).iter().map(|c| c.norm()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn envelope_of_am_signal() {
        let fs = 1000.0;
        let x: Vec<f64> = (0..1000)
            .map(|i| {
                let t = i as f64 / fs;
                (1.0 + 0.5 * (2.0 * std::f64::consts::PI * 5.0 * t).cos()) * (2.0 * std::f64::consts::PI * 100.0 * t).cos()
            })
            .collect();
        let e = envelope(&x);
        for (offset, &sample) in e[100..900].iter().enumerate() {
            let index = 100 + offset;
            let t = index as f64 / fs;
            let expect = 1.0 + 0.5 * (2.0 * std::f64::consts::PI * 5.0 * t).cos();
            assert!((sample - expect).abs() < 0.01);
        }
    }
}
