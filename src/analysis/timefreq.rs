//! Zeit-Frequenz-Darstellungen: Spektrogramm, STFT, CWT, Wasserfall.

use crate::dsp::{cwt, spectral};
use crate::report::{AnalysisOutput, PlotSpec, Series, Table, Value};

use super::Signal;

/// Begrenzt eine Matrix auf höchstens `max_x` Spalten (Maximum je Block), damit
/// Anzeige und Export auch bei langen Messungen schnell bleiben.
fn reduce_cols(z: &[Vec<f64>], x: &[f64], max_x: usize) -> (Vec<f64>, Vec<Vec<f64>>) {
    let n = x.len();
    if n <= max_x {
        return (x.to_vec(), z.to_vec());
    }
    let step = n.div_ceil(max_x);
    let xs: Vec<f64> = x.iter().step_by(step).copied().collect();
    let zs = z
        .iter()
        .map(|row| row.chunks(step).map(|c| c.iter().copied().fold(f64::MIN, f64::max)).collect())
        .collect();
    (xs, zs)
}

fn to_db(z: &mut [Vec<f64>]) {
    let max = z.iter().flatten().copied().fold(0.0f64, f64::max).max(1e-300);
    for row in z.iter_mut() {
        for v in row.iter_mut() {
            *v = 10.0 * (v.max(max * 1e-12) / max).log10();
        }
    }
}

pub fn spectrogram(sig: &Signal, nperseg: usize, overlap_pct: f64) -> AnalysisOutput {
    let nperseg = spectral::segment_length(sig.values.len(), nperseg);
    let nov = (((nperseg as f64) * overlap_pct / 100.0) as usize).min(nperseg - 1);
    let tf = spectral::spectrogram(&sig.values, sig.fs, nperseg, nov);
    let mut z = tf.values.clone();
    to_db(&mut z);
    let (t, z) = reduce_cols(&z, &tf.time, 600);
    let mut out = AnalysisOutput::new(tr!("Zeit-Frequenz", "Time–frequency"), tr!("Spektrogramm", "Spectrogram"), sig.label());
    out.tables.push(Table::key_values(
        "Parameter",
        vec![
            (tr!("Segmentlänge", "Segment length"), nperseg.into(), tr!("Werte", "Samples")),
            (tr!("Überlappung", "Overlap"), Value::Num(100.0 * nov as f64 / nperseg as f64), "%"),
            (tr!("Zeitschritte", "Time steps"), tf.time.len().into(), ""),
            (tr!("Frequenzauflösung", "Frequency resolution"), Value::Num(sig.fs / nperseg as f64), "Hz"),
        ],
    ));
    out.plots.push(PlotSpec::Heatmap {
        title: tr_fmt!("Spektrogramm – {}", "Spectrogram – {}", sig.name),
        x_label: tr!("Zeit [s]", "Time [s]").into(),
        y_label: tr!("Frequenz [Hz]", "Frequency [Hz]").into(),
        z_label: tr!("Leistung [dB re max]", "Power [dB re max]").into(),
        x: t.iter().map(|v| v + sig.t0).collect(),
        y: tf.freq,
        z,
        log_y: false,
    });
    out
}

pub fn stft(sig: &Signal, nperseg: usize) -> AnalysisOutput {
    let nperseg = spectral::segment_length(sig.values.len(), nperseg);
    let tf = spectral::stft(&sig.values, sig.fs, nperseg, nperseg / 2);
    let (t, z) = reduce_cols(&tf.values, &tf.time, 600);
    let mut out = AnalysisOutput::new(
        tr!("Zeit-Frequenz", "Time–frequency"),
        tr!("Kurzzeit-Fourier-Transformation (STFT)", "Short-time Fourier transform (STFT)"),
        sig.label(),
    );
    out.plots.push(PlotSpec::Heatmap {
        title: tr_fmt!("STFT-Betrag – {}", "STFT magnitude – {}", sig.name),
        x_label: tr!("Zeit [s]", "Time [s]").into(),
        y_label: tr!("Frequenz [Hz]", "Frequency [Hz]").into(),
        z_label: format!("Amplitude [{}]", sig.unit_or("–")),
        x: t.iter().map(|v| v + sig.t0).collect(),
        y: tf.freq,
        z,
        log_y: false,
    });
    out
}

pub fn wavelet(sig: &Signal) -> AnalysisOutput {
    let c = cwt::morlet_cwt(&sig.values, sig.fs, 64, 6.0, 800);
    let mut out = AnalysisOutput::new(
        tr!("Zeit-Frequenz", "Time–frequency"),
        tr!("Wavelet-Skalogramm (Morlet)", "Wavelet scalogram (Morlet)"),
        sig.label(),
    );
    // Frequenzen absteigend → für die Darstellung aufsteigend sortieren
    let mut idx: Vec<usize> = (0..c.freq.len()).collect();
    idx.sort_by(|&a, &b| c.freq[a].total_cmp(&c.freq[b]));
    let mut z: Vec<Vec<f64>> = idx.iter().map(|&i| c.power[i].clone()).collect();
    to_db(&mut z);
    out.summary.push(
        tr!(
            "Morlet-Wavelet ω₀ = 6, 64 Skalen, Leistung in dB bezogen auf das Maximum.",
            "Morlet wavelet ω₀ = 6, 64 scales, with power in dB relative to the maximum."
        )
        .into(),
    );
    out.plots.push(PlotSpec::Heatmap {
        title: tr_fmt!("Wavelet-Skalogramm – {}", "Wavelet scalogram – {}", sig.name),
        x_label: tr!("Zeit [s]", "Time [s]").into(),
        y_label: tr!("Frequenz [Hz]", "Frequency [Hz]").into(),
        z_label: tr!("Leistung [dB re max]", "Power [dB re max]").into(),
        x: c.time.iter().map(|v| v + sig.t0).collect(),
        y: idx.iter().map(|&i| c.freq[i]).collect(),
        z,
        log_y: true,
    });
    out
}

/// Wasserfall: Spektren über der Zeit als versetzte Linien (pseudo-3D).
pub fn waterfall(sig: &Signal, nperseg: usize, n_lines: usize) -> AnalysisOutput {
    let nperseg = spectral::segment_length(sig.values.len(), nperseg);
    let tf = spectral::stft(&sig.values, sig.fs, nperseg, nperseg / 2);
    let nt = tf.time.len();
    let step = nt.div_ceil(n_lines.max(1)).max(1);
    let max = tf.values.iter().flatten().copied().fold(0.0f64, f64::max).max(1e-300);
    let mut series = Vec::new();
    for (k, ti) in (0..nt).step_by(step).enumerate() {
        let offset = k as f64 * 0.25 * max;
        let y: Vec<f64> = tf.values.iter().map(|row| row[ti] + offset).collect();
        series.push(Series::line(format!("t = {:.3} s", tf.time[ti] + sig.t0), tf.freq.clone(), y));
    }
    let mut out = AnalysisOutput::new(tr!("Zeit-Frequenz", "Time–frequency"), tr!("Wasserfalldiagramm", "Waterfall plot"), sig.label());
    out.summary.push(
        tr!(
            "Jede Linie ist ein Spektrum; die Linien sind zeitlich nach oben versetzt.",
            "Each line is a spectrum; later times are plotted with a greater vertical offset."
        )
        .into(),
    );
    out.plots.push(PlotSpec::xy(
        tr_fmt!("Wasserfall – {}", "Waterfall – {}", sig.name),
        tr!("Frequenz [Hz]", "Frequency [Hz]"),
        tr_fmt!("Amplitude [{}] (versetzt)", "Amplitude [{}] (offset)", sig.unit_or("–")),
        series,
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_signal_uses_actual_segment_length_before_calculating_overlap() {
        let sig = Signal {
            name: "Kurz".into(),
            unit: "V".into(),
            values: vec![0.0; 100],
            fs: 1000.0,
            t0: 0.0,
            processing: None,
        };
        let sp = spectrogram(&sig, 1024, 50.0);
        let rows = &sp.tables[0].rows;
        assert!(matches!(rows[0][1], Value::Int(100)));
        assert!(matches!(rows[1][1], Value::Num(50.0)));
        assert!(matches!(rows[3][1], Value::Num(10.0)));
        let PlotSpec::Heatmap { x, .. } = &stft(&sig, 1024).plots[0] else {
            panic!("expected an STFT heatmap");
        };
        assert_eq!(x, &[0.0, 0.05, 0.1]);
    }
}
