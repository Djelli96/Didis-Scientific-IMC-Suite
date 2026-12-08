//! Frequenzbereich: FFT mit Oberwellen, PSD (Welch), Bandleistungen, Terzspektrum.

use anyhow::{Result, ensure};

use crate::dsp::{self, fft::amplitude_spectrum, spectral, window::Window};
use crate::report::{AnalysisOutput, DataBlock, PlotSpec, Series, SeriesStyle, Table, Value, fmt_num};

use super::Signal;

#[derive(Clone, Debug, Default)]
pub struct Spectrum {
    pub freq: Vec<f64>,
    pub amp: Vec<f64>,
    pub phase: Vec<f64>,
    pub dominant_freq: f64,
    pub dominant_amp: f64,
    pub harmonics: Vec<Harmonic>,
    pub df: f64,
}

#[derive(Clone, Debug)]
pub struct Harmonic {
    pub order: usize,
    pub expected: f64,
    pub measured: f64,
    pub amplitude: f64,
    pub relative: f64,
}

/// Amplitudenspektrum mit Fensterkorrektur (Amplitudentreue für Sinusanteile).
pub fn spectrum(x: &[f64], fs: f64, window: Window, n_harmonics: usize) -> Spectrum {
    let n = x.len();
    if n < 4 {
        return Spectrum::default();
    }
    let xd = dsp::detrend_constant(x);
    let w = window.coefficients(n);
    let gain = w.iter().sum::<f64>() / n as f64; // kohärente Verstärkung
    let xw: Vec<f64> = xd.iter().zip(&w).map(|(a, b)| a * b).collect();
    let (freq, mut amp, phase) = amplitude_spectrum(&xw, fs);
    amp.iter_mut().for_each(|a| *a /= gain);
    let k = if amp.len() > 1 {
        (1..amp.len()).max_by(|&a, &b| amp[a].total_cmp(&amp[b])).unwrap()
    } else {
        0
    };
    // Frequenz per Parabel-Interpolation verfeinern (Auflösung besser als df)
    let df = fs / n as f64;
    let f0 = refine_peak(&amp, k) * df;
    let harmonics = harmonics(&freq, &amp, f0, n_harmonics, 0.03, df);
    Spectrum {
        dominant_freq: f0,
        dominant_amp: amp[k],
        harmonics,
        freq,
        amp,
        phase,
        df,
    }
}

fn refine_peak(a: &[f64], k: usize) -> f64 {
    if k == 0 || k + 1 >= a.len() {
        return k as f64;
    }
    let (l, c, r) = (a[k - 1], a[k], a[k + 1]);
    let d = l - 2.0 * c + r;
    if d.abs() < 1e-300 { k as f64 } else { k as f64 + 0.5 * (l - r) / d }
}

pub fn harmonics(freq: &[f64], amp: &[f64], f0: f64, n: usize, tol: f64, df: f64) -> Vec<Harmonic> {
    let mut out = Vec::new();
    if f0 <= 0.0 || amp.len() < 2 {
        return out;
    }
    let a0 = amp[(1..amp.len()).max_by(|&a, &b| amp[a].total_cmp(&amp[b])).unwrap()];
    for order in 2..=n + 1 {
        let target = f0 * order as f64;
        let win = (target * tol).max(2.0 * df);
        let best = freq
            .iter()
            .enumerate()
            .filter(|(_, f)| (**f - target).abs() <= win)
            .max_by(|a, b| amp[a.0].total_cmp(&amp[b.0]));
        if let Some((i, f)) = best {
            out.push(Harmonic {
                order,
                expected: target,
                measured: *f,
                amplitude: amp[i],
                relative: amp[i] / a0,
            });
        }
    }
    out
}

pub fn fft_analysis(sig: &Signal, window: Window, n_harmonics: usize) -> Result<AnalysisOutput> {
    ensure!(
        sig.values.len() >= 4,
        tr!("Für die FFT sind mindestens vier Werte erforderlich", "The FFT requires at least four samples")
    );
    let sp = spectrum(&sig.values, sig.fs, window, n_harmonics);
    let mut out = AnalysisOutput::new(tr!("Frequenzbereich", "Frequency domain"), tr!("FFT-Spektrum", "FFT spectrum"), sig.label());
    let u = sig.unit.as_str();
    out.tables.push(Table::key_values(
        tr!("Spektrum", "Spectrum"),
        vec![
            (tr!("Fenster", "Window"), Value::Text(window.name().into()), ""),
            (tr!("Frequenzauflösung Δf", "Frequency resolution Δf"), sp.df.into(), "Hz"),
            (tr!("Dominante Frequenz", "Dominant frequency"), sp.dominant_freq.into(), "Hz"),
            (tr!("Amplitude (Spitze)", "Peak amplitude"), sp.dominant_amp.into(), u),
            (tr!("Nyquist-Frequenz", "Nyquist frequency"), (sig.fs / 2.0).into(), "Hz"),
        ],
    ));
    let mut h = Table::new(
        tr!("Oberwellen", "Harmonics"),
        &[
            tr!("Ordnung", "Order"),
            tr!("Soll [Hz]", "Expected [Hz]"),
            tr!("Gemessen [Hz]", "Measured [Hz]"),
            "Amplitude",
            tr!("Relativ zur Grundwelle [%]", "Relative to fundamental [%]"),
        ],
    );
    for hm in &sp.harmonics {
        h.push(vec![
            Value::Int(hm.order as i64),
            hm.expected.into(),
            hm.measured.into(),
            hm.amplitude.into(),
            (hm.relative * 100.0).into(),
        ]);
    }
    out.tables.push(h);
    let thd = if sp.dominant_amp > 0.0 {
        sp.harmonics.iter().map(|h| h.amplitude.powi(2)).sum::<f64>().sqrt() / sp.dominant_amp * 100.0
    } else {
        f64::NAN
    };
    out.summary.push(tr_fmt!(
        "Dominante Frequenz {} Hz mit Amplitude {} {u}; Klirrfaktor (THD, {} Oberwellen) {} %.",
        "Dominant frequency {} Hz with amplitude {} {u}; total harmonic distortion (THD, {} harmonics) {}%.",
        fmt_num(sp.dominant_freq),
        fmt_num(sp.dominant_amp),
        sp.harmonics.len(),
        fmt_num(thd)
    ));
    let (fx, fy) = dsp::decimate_minmax(&sp.freq, &sp.amp, 5000);
    let vlines = sp.harmonics.iter().map(|h| (h.measured, format!("{}.", h.order))).collect();
    out.plots.push(
        PlotSpec::xy(
            tr_fmt!("Amplitudenspektrum – {}", "Amplitude spectrum – {}", sig.name),
            tr!("Frequenz [Hz]", "Frequency [Hz]"),
            format!("Amplitude [{}]", sig.unit_or("–")),
            vec![Series::line("Amplitude", fx, fy)],
        )
        .with_vlines(vlines),
    );
    out.data.push(DataBlock {
        name: format!("FFT {}", sig.name),
        columns: vec![
            (tr!("Frequenz [Hz]", "Frequency [Hz]").into(), sp.freq.clone()),
            (format!("Amplitude [{}]", sig.unit_or("–")), sp.amp.clone()),
        ],
        chart: true,
        log_y: false,
    });
    Ok(out)
}

pub fn psd_analysis(sig: &Signal, nperseg: usize, window: Window) -> AnalysisOutput {
    let p = spectral::welch(&sig.values, sig.fs, nperseg, window);
    let mut out = AnalysisOutput::new(
        tr!("Frequenzbereich", "Frequency domain"),
        tr!("Leistungsdichtespektrum (Welch)", "Power spectral density (Welch)"),
        sig.label(),
    );
    let df = if p.freq.len() > 1 { p.freq[1] - p.freq[0] } else { 0.0 };
    let total: f64 = p.psd.iter().sum::<f64>() * df;
    let u = sig.unit_or("–");
    out.tables.push(Table::key_values(
        "PSD",
        vec![
            (tr!("Segmentlänge", "Segment length"), p.nperseg.into(), tr!("Werte", "Samples")),
            (tr!("Frequenzauflösung Δf", "Frequency resolution Δf"), df.into(), "Hz"),
            (
                tr!("Gesamt-RMS aus PSD (ohne DC)", "Total RMS from PSD (excluding DC)"),
                total.sqrt().into(),
                u.as_str(),
            ),
        ],
    ));
    let unit = format!("{u}²/Hz");
    let pos: Vec<(f64, f64)> = p.freq.iter().zip(&p.psd).filter(|(_, v)| **v > 0.0).map(|(f, v)| (*f, *v)).collect();
    out.plots.push(
        PlotSpec::xy(
            format!("PSD – {}", sig.name),
            tr!("Frequenz [Hz]", "Frequency [Hz]"),
            format!("PSD [{unit}]"),
            vec![Series::line("PSD", pos.iter().map(|p| p.0).collect(), pos.iter().map(|p| p.1).collect())],
        )
        .log_y(),
    );
    out.data.push(DataBlock {
        name: format!("PSD {}", sig.name),
        columns: vec![
            (tr!("Frequenz [Hz]", "Frequency [Hz]").into(), p.freq.clone()),
            (format!("PSD [{unit}]"), p.psd.clone()),
        ],
        chart: true,
        log_y: true,
    });
    out
}

/// Bandleistungen. Die alte Version summierte Amplituden (physikalisch bedeutungslos);
/// hier wird die Leistung je Band aus der PSD integriert und als RMS und Anteil
/// angegeben. Bandgrenzen frei wählbar.
pub fn band_power(sig: &Signal, edges: &[f64]) -> AnalysisOutput {
    let p = spectral::welch(&sig.values, sig.fs, 4096, Window::Hann);
    let df = if p.freq.len() > 1 { p.freq[1] - p.freq[0] } else { 1.0 };
    let total: f64 = p.psd.iter().skip(1).sum::<f64>() * df;
    let mut out = AnalysisOutput::new(
        tr!("Frequenzbereich", "Frequency domain"),
        tr!("Leistung in Frequenzbändern", "Power by frequency band"),
        sig.label(),
    );
    let mut t = Table::new(
        tr!("Frequenzbänder", "Frequency bands"),
        &["Band", "RMS", tr!("Leistungsanteil [%]", "Power share [%]")],
    );
    let nyquist = sig.fs / 2.0;
    let mut e: Vec<f64> = edges.iter().copied().filter(|f| *f > 0.0 && *f < nyquist).collect();
    e.sort_by(f64::total_cmp);
    e.insert(0, 0.0);
    e.push(nyquist);
    e.dedup();
    let mut labels = Vec::new();
    let mut shares = Vec::new();
    for w in e.windows(2) {
        let pw: f64 = p
            .freq
            .iter()
            .zip(&p.psd)
            .filter(|(f, _)| **f > 0.0 && **f >= w[0] && (**f < w[1] || w[1] == nyquist))
            .map(|(_, v)| v * df)
            .sum();
        let label = format!("{}–{} Hz", fmt_num(w[0]), fmt_num(w[1]));
        let share = if total > 0.0 { 100.0 * pw / total } else { 0.0 };
        t.push(vec![Value::Text(label.clone()), pw.sqrt().into(), share.into()]);
        labels.push(label);
        shares.push(share);
    }
    out.tables.push(t);
    let x: Vec<f64> = (0..shares.len()).map(|i| i as f64).collect();
    out.plots.push(PlotSpec::xy(
        tr_fmt!("Leistungsanteile – {} ({})", "Power shares – {} ({})", sig.name, labels.join(" | ")),
        tr!("Band-Nr.", "Band number"),
        tr!("Anteil [%]", "Share [%]"),
        vec![Series::line(tr!("Anteil", "Share"), x, shares).with_style(SeriesStyle::Bars)],
    ));
    out
}

/// Terz- (fraction = 3) bzw. Oktavspektrum (fraction = 1).
pub fn octave_spectrum(sig: &Signal, fraction: usize) -> Result<AnalysisOutput> {
    let nper = ((sig.fs / 0.5) as usize).clamp(256, 1 << 16).min(sig.values.len());
    let p = spectral::welch(&sig.values, sig.fs, nper, Window::Hann);
    let bands = spectral::fractional_octave_bands(&p, fraction, 1.0, sig.fs / 2.56)?;
    let name = if fraction == 3 {
        tr!("Terzspektrum", "One-third-octave spectrum").to_string()
    } else {
        tr_fmt!("1/{fraction}-Oktavspektrum", "1/{fraction}-octave spectrum")
    };
    let mut out = AnalysisOutput::new(tr!("Frequenzbereich", "Frequency domain"), name.clone(), sig.label());
    let u = sig.unit_or("–");
    let mut t = Table::new(
        tr!("Bänder", "Bands"),
        &[
            tr!("Mittenfrequenz [Hz]", "Center frequency [Hz]"),
            "RMS",
            tr!("Pegel [dB re 1]", "Level [dB re 1]"),
        ],
    );
    for (fm, rms) in &bands {
        t.push(vec![(*fm).into(), (*rms).into(), (20.0 * rms.max(1e-300).log10()).into()]);
    }
    out.tables.push(t.with_note(tr_fmt!(
        "RMS in {u}; Bänder nach IEC 61260 (Basis 10).",
        "RMS in {u}; bands according to IEC 61260 (base 10)."
    )));
    out.plots.push(
        PlotSpec::xy(
            format!("{name} – {}", sig.name),
            tr!("Mittenfrequenz [Hz]", "Center frequency [Hz]"),
            format!("RMS [{u}]"),
            vec![Series::line("RMS", bands.iter().map(|b| b.0).collect(), bands.iter().map(|b| b.1).collect()).with_style(SeriesStyle::Stems)],
        )
        .log_x(),
    );
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    #[test]
    fn fft_output_uses_english_labels_and_summary() {
        std::thread::spawn(|| {
            crate::locale::Language::English.set();
            let sig = Signal {
                name: "Signal".into(),
                unit: "V".into(),
                values: (0..256).map(|i| (2.0 * PI * i as f64 / 16.0).sin()).collect(),
                fs: 256.0,
                t0: 0.0,
                processing: None,
            };
            let output = fft_analysis(&sig, Window::Hann, 1).unwrap();
            assert_eq!(output.section, "Frequency domain");
            assert_eq!(output.title, "FFT spectrum");
            assert_eq!(output.tables[0].rows[2][0], Value::Text("Dominant frequency".into()));
            assert_eq!(output.tables[1].title, "Harmonics");
            assert!(output.summary[0].starts_with("Dominant frequency"));
            assert_eq!(output.plots[0].title(), "Amplitude spectrum – Signal");
            assert_eq!(output.data[0].columns[0].0, "Frequency [Hz]");
        })
        .join()
        .unwrap();
    }

    #[test]
    fn fft_rejects_short_signals_and_omits_thd_without_a_fundamental() {
        let mut signal = Signal {
            name: "Constant".into(),
            unit: "V".into(),
            values: vec![3.0; 128],
            fs: 128.0,
            t0: 0.0,
            processing: None,
        };
        let report = fft_analysis(&signal, Window::Hann, 5).unwrap();
        assert!(report.summary[0].contains(tr!(") – %", ") –%")));
        signal.values.truncate(3);
        assert!(fft_analysis(&signal, Window::Hann, 5).is_err());
    }

    #[test]
    fn band_power_has_zero_shares_when_total_power_is_zero() {
        let signal = Signal {
            name: "Constant".into(),
            unit: "V".into(),
            values: vec![3.0; 128],
            fs: 128.0,
            t0: 0.0,
            processing: None,
        };
        let report = band_power(&signal, &[20.0]);
        assert!(report.tables[0].rows.iter().all(|row| row[2] == Value::Num(0.0)));
    }

    #[test]
    fn band_power_partitions_all_non_dc_bins_including_nyquist() {
        let sig = Signal {
            name: "Nyquist".into(),
            unit: "V".into(),
            values: (0..256).map(|i| if i % 2 == 0 { 1.0 } else { -1.0 }).collect(),
            fs: 256.0,
            t0: 0.0,
            processing: None,
        };
        let out = band_power(&sig, &[100.0, 20.0, 100.0]);
        let rows = &out.tables[0].rows;
        assert_eq!(rows.len(), 3);
        let shares: Vec<f64> = rows
            .iter()
            .map(|row| match &row[2] {
                Value::Num(value) => *value,
                _ => panic!("expected a numeric power share"),
            })
            .collect();
        assert!((shares.iter().sum::<f64>() - 100.0).abs() < 1e-10);
        assert!(shares[2] > 99.9);
    }

    #[test]
    fn hann_amplitude_correct_and_refined_frequency() {
        let fs = 1000.0;
        // 50,3 Hz liegt zwischen zwei Bins
        let x: Vec<f64> = (0..2000).map(|i| 2.0 * (2.0 * PI * 50.3 * i as f64 / fs).sin()).collect();
        let sp = spectrum(&x, fs, Window::FlatTop, 3);
        assert!((sp.dominant_freq - 50.3).abs() < 0.05, "f = {}", sp.dominant_freq);
        assert!((sp.dominant_amp - 2.0).abs() < 0.02, "A = {}", sp.dominant_amp);
    }
}
