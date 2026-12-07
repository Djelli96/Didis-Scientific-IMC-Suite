//! Kontinuierliche Wavelet-Transformation (Morlet) über FFT – O(S·N log N)
//! statt der direkten Faltung der alten Version (O(S·N²), die bei langen Signalen
//! die Oberfläche minutenlang blockierte). Normierung nach Torrence & Compo (1998).

use std::f64::consts::PI;

use super::fft::{C64, fft, ifft, next_pow2};

#[derive(Clone, Debug, Default)]
pub struct Cwt {
    /// Skalen in Sekunden
    pub scales: Vec<f64>,
    /// Zugehörige Fourier-Frequenzen in Hz
    pub freq: Vec<f64>,
    pub time: Vec<f64>,
    /// `power[skala][zeit]` (zeitlich dezimiert auf höchstens `max_cols`)
    pub power: Vec<Vec<f64>>,
}

pub fn morlet_cwt(x: &[f64], fs: f64, n_scales: usize, w0: f64, max_cols: usize) -> Cwt {
    let n = x.len();
    if n < 8 || fs <= 0.0 {
        return Cwt::default();
    }
    let dt = 1.0 / fs;
    let m = next_pow2(n);
    let mean = super::mean(x);
    let mut buf = vec![C64::new(0.0, 0.0); m];
    for (i, v) in x.iter().enumerate() {
        buf[i].re = v - mean;
    }
    let xf = fft(&buf);
    let omega: Vec<f64> = (0..m)
        .map(|k| {
            let kk = if k <= m / 2 { k as f64 } else { k as f64 - m as f64 };
            2.0 * PI * kk / (m as f64 * dt)
        })
        .collect();

    let s_min = 2.0 * dt;
    let s_max = (n as f64 * dt / 4.0).max(s_min * 2.0);
    let n_scales = n_scales.max(2);
    let scales: Vec<f64> = (0..n_scales).map(|i| s_min * (s_max / s_min).powf(i as f64 / (n_scales - 1) as f64)).collect();
    let fourier_factor = 4.0 * PI / (w0 + (2.0 + w0 * w0).sqrt());
    let freq: Vec<f64> = scales.iter().map(|s| 1.0 / (fourier_factor * s)).collect();

    let step = (n / max_cols.max(1)).max(1);
    let time: Vec<f64> = (0..n).step_by(step).map(|i| i as f64 * dt).collect();
    let norm0 = PI.powf(-0.25);
    let power = scales
        .iter()
        .map(|&s| {
            let fac = (2.0 * PI * s / dt).sqrt() * norm0;
            let prod: Vec<C64> = xf
                .iter()
                .zip(&omega)
                .map(|(v, &w)| {
                    if w > 0.0 {
                        v * (fac * (-0.5 * (s * w - w0).powi(2)).exp())
                    } else {
                        C64::new(0.0, 0.0)
                    }
                })
                .collect();
            let w = ifft(&prod);
            (0..n).step_by(step).map(|i| w[i].norm_sqr()).collect()
        })
        .collect();
    Cwt { scales, freq, time, power }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peak_at_signal_frequency() {
        let fs = 1000.0;
        let x: Vec<f64> = (0..4096).map(|i| (2.0 * PI * 50.0 * i as f64 / fs).sin()).collect();
        let c = morlet_cwt(&x, fs, 64, 6.0, 512);
        let mid = c.time.len() / 2;
        let best = (0..c.scales.len()).max_by(|&a, &b| c.power[a][mid].total_cmp(&c.power[b][mid])).unwrap();
        assert!((c.freq[best] - 50.0).abs() / 50.0 < 0.1, "f = {}", c.freq[best]);
    }
}
