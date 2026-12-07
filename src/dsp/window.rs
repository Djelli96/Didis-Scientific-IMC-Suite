//! Fensterfunktionen.

use std::f64::consts::PI;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Window {
    Rectangular,
    Hann,
    Hamming,
    FlatTop,
}

impl Window {
    pub const ALL: [Window; 4] = [Window::Hann, Window::Hamming, Window::FlatTop, Window::Rectangular];

    pub fn name(self) -> &'static str {
        match self {
            Window::Rectangular => tr!("Rechteck", "Rectangular"),
            Window::Hann => "Hann",
            Window::Hamming => "Hamming",
            Window::FlatTop => "Flat-Top",
        }
    }

    /// Periodisches Fenster (wie `scipy.signal.get_window`, für Spektralanalyse).
    pub fn coefficients(self, n: usize) -> Vec<f64> {
        let nf = n as f64;
        (0..n)
            .map(|i| {
                let x = 2.0 * PI * i as f64 / nf;
                match self {
                    Window::Rectangular => 1.0,
                    Window::Hann => 0.5 - 0.5 * x.cos(),
                    Window::Hamming => 0.54 - 0.46 * x.cos(),
                    Window::FlatTop => {
                        0.21557895 - 0.41663158 * x.cos() + 0.277263158 * (2.0 * x).cos() - 0.083578947 * (3.0 * x).cos() + 0.006947368 * (4.0 * x).cos()
                    }
                }
            })
            .collect()
    }
}

pub fn hann(n: usize) -> Vec<f64> {
    Window::Hann.coefficients(n)
}
