//! FFT-Hilfsfunktionen auf Basis von `rustfft`.

use std::cell::RefCell;

use num_complex::Complex64;
use rustfft::FftPlanner;

pub type C64 = Complex64;

thread_local! {
    static PLANNER: RefCell<FftPlanner<f64>> = RefCell::new(FftPlanner::new());
}

/// Komplexe FFT (vorwärts), beliebige Länge.
pub fn fft(x: &[C64]) -> Vec<C64> {
    let mut buf = x.to_vec();
    if buf.is_empty() {
        return buf;
    }
    PLANNER.with_borrow_mut(|planner| planner.plan_fft_forward(buf.len())).process(&mut buf);
    buf
}

/// Inverse FFT, normiert mit 1/N.
pub fn ifft(x: &[C64]) -> Vec<C64> {
    let mut buf = x.to_vec();
    if buf.is_empty() {
        return buf;
    }
    let n = buf.len() as f64;
    PLANNER.with_borrow_mut(|planner| planner.plan_fft_inverse(buf.len())).process(&mut buf);
    buf.iter_mut().for_each(|v| *v /= n);
    buf
}

/// FFT eines reellen Signals, einseitig: Bins `0..=n/2`.
pub fn rfft(x: &[f64]) -> Vec<C64> {
    let n = x.len();
    let full = fft(&x.iter().map(|&v| C64::new(v, 0.0)).collect::<Vec<_>>());
    full.into_iter().take(n / 2 + 1).collect()
}

/// Inverse zur einseitigen FFT (Länge `n` des Originalsignals).
pub fn irfft(spec: &[C64], n: usize) -> Vec<f64> {
    if n == 0 {
        return Vec::new();
    }
    let mut full = vec![C64::new(0.0, 0.0); n];
    for (k, v) in spec.iter().enumerate().take(n / 2 + 1) {
        full[k] = *v;
        if k > 0 && k < n - k {
            full[n - k] = v.conj();
        }
    }
    ifft(&full).into_iter().map(|c| c.re).collect()
}

/// Frequenzachse zur einseitigen FFT.
pub fn rfftfreq(n: usize, fs: f64) -> Vec<f64> {
    (0..=n / 2).map(|k| k as f64 * fs / n as f64).collect()
}

pub fn next_pow2(n: usize) -> usize {
    n.max(1).next_power_of_two()
}

/// Einseitiges Amplitudenspektrum (Spitzenwert-skaliert wie `2/N * |X|`).
/// DC und Nyquist werden nicht verdoppelt.
pub fn amplitude_spectrum(x: &[f64], fs: f64) -> (Vec<f64>, Vec<f64>, Vec<f64>) {
    let n = x.len();
    if n == 0 {
        return (vec![], vec![], vec![]);
    }
    let spec = rfft(x);
    let freq = rfftfreq(n, fs);
    let mut amp: Vec<f64> = spec.iter().map(|c| 2.0 * c.norm() / n as f64).collect();
    amp[0] /= 2.0;
    if n.is_multiple_of(2)
        && let Some(last) = amp.last_mut()
    {
        *last /= 2.0;
    }
    let phase = spec.iter().map(|c| c.arg()).collect();
    (freq, amp, phase)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_inverse_ignores_any_supplied_spectrum() {
        assert!(irfft(&[C64::new(1.0, 0.0)], 0).is_empty());
    }

    #[test]
    fn thread_local_planner_reuses_forward_plan() {
        let first = PLANNER.with_borrow_mut(|planner| planner.plan_fft_forward(16));
        let _ = fft(&[C64::new(1.0, 0.0); 16]);
        let second = PLANNER.with_borrow_mut(|planner| planner.plan_fft_forward(16));
        assert!(std::sync::Arc::ptr_eq(&first, &second));
    }

    #[test]
    fn sine_amplitude() {
        let fs = 1000.0;
        let x: Vec<f64> = (0..1000).map(|i| 3.0 * (2.0 * std::f64::consts::PI * 50.0 * i as f64 / fs).sin()).collect();
        let (f, a, _) = amplitude_spectrum(&x, fs);
        let k = a.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).unwrap().0;
        assert!((f[k] - 50.0).abs() < 1e-9);
        assert!((a[k] - 3.0).abs() < 1e-9);
    }

    #[test]
    fn roundtrip() {
        let x: Vec<f64> = (0..37).map(|i| (i as f64).sin()).collect();
        let y = irfft(&rfft(&x), x.len());
        for (a, b) in x.iter().zip(&y) {
            assert!((a - b).abs() < 1e-10);
        }
    }
}
