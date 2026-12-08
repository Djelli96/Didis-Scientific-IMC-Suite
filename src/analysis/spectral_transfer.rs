//! Paired Welch spectra and H1 estimation on recorded, coincident samples.

use anyhow::{Result, ensure};
use rustfft::FftPlanner;

use crate::{
    data::{Channel, XAxis, trigger_time_offset},
    dsp::{self, fft::C64, window::Window},
    report::{AnalysisOutput, DataBlock, PlotSpec, Series, Table},
};

#[derive(Clone, Copy, Debug)]
pub struct Settings {
    pub segment_len: usize,
    pub overlap_pct: f64,
    pub window: Window,
}

#[derive(Debug)]
pub struct TransferSpectrum {
    pub frequencies: Vec<f64>,
    /// One-sided Welch cross spectral density conj(X) · Y (input → output).
    pub cross_density: Vec<C64>,
    /// H1 = Sxy / Sxx. Unexcited bins and DC are undefined (NaN).
    pub h1: Vec<C64>,
    pub coherence: Vec<f64>,
    pub common_samples: usize,
    pub sample_rate: f64,
    pub segments: usize,
    pub overlap_samples: usize,
    pub has_absolute_triggers: bool,
}

struct CommonSamples<'a> {
    input: &'a [f64],
    output: &'a [f64],
    fs: f64,
    has_absolute_triggers: bool,
}

#[derive(Clone, Copy)]
struct Grid {
    start: f64,
    step: f64,
}

fn time_matches(a: f64, b: f64, step: f64) -> bool {
    let rounding = a.abs().max(b.abs()) * f64::EPSILON * 4.0;
    let tolerance = (step * 1e-6 + rounding).min(step * 1e-3);
    (a - b).abs() <= tolerance
}

fn grid(channel: &Channel) -> Result<Grid> {
    ensure!(
        channel.x_is_time && channel.len() >= 2,
        tr_fmt!(
            "Kanal '{}' braucht eine Zeitachse mit mindestens zwei Werten",
            "Channel '{}' needs a time axis with at least two samples",
            channel.name
        )
    );
    let start = channel.x_at(0);
    let last = channel.x_at(channel.len() - 1);
    let step = match &channel.x {
        XAxis::Uniform { dx, .. } => *dx,
        XAxis::Explicit(times) => {
            ensure!(times.len() == channel.len(), "Channel '{}': X/Y lengths differ", channel.name);
            (last - start) / (channel.len() - 1) as f64
        }
    };
    ensure!(
        start.is_finite() && last.is_finite() && last > start && step.is_finite() && step > 0.0 && step.recip().is_finite(),
        tr_fmt!("Kanal '{}': ungültiges Zeitraster", "Channel '{}': invalid time grid", channel.name)
    );
    if let XAxis::Explicit(times) = &channel.x {
        ensure!(
            times.windows(2).all(|pair| pair[0] < pair[1])
                && times
                    .iter()
                    .enumerate()
                    .all(|(index, &time)| time_matches(time, start + index as f64 * step, step)),
            tr_fmt!(
                "Kanal '{}': ungleichmäßige Zeitachse oder Lücke. Zusammenhängendes Segment auswählen.",
                "Channel '{}': nonuniform time axis or gap. Select a contiguous acquisition segment.",
                channel.name
            )
        );
    }
    Ok(Grid { start, step })
}

fn check_recorded_span(channel: &Channel, start: usize, count: usize) -> Result<()> {
    let end = start + count;
    ensure!(
        channel.values[start..end].iter().all(|sample| sample.is_finite()),
        tr_fmt!(
            "Kanal '{}': ungültige Samples im gemeinsamen Zeitbereich",
            "Channel '{}': non-finite samples in the common time span",
            channel.name
        )
    );
    if channel.metadata.segments.is_empty() {
        return Ok(());
    }

    // Verify that reliable segment metadata covers the overlap without index holes.
    let mut covered = start;
    for segment in &channel.metadata.segments {
        if segment.len == 0 {
            continue;
        }
        let segment_end = segment
            .start
            .checked_add(segment.len)
            .filter(|&segment_end| segment_end <= channel.len())
            .ok_or_else(|| anyhow::anyhow!("Channel '{}': invalid acquisition segment", channel.name))?;
        if segment_end <= covered {
            continue;
        }
        if segment.start > covered {
            break;
        }
        covered = segment_end;
        if covered >= end {
            return Ok(());
        }
    }
    anyhow::bail!(tr_fmt!(
        "Kanal '{}': der gemeinsame Zeitbereich enthält eine Aufnahmelücke",
        "Channel '{}': the common time span contains an acquisition gap",
        channel.name
    ));
}

fn common_samples<'a>(input: &'a Channel, output: &'a Channel) -> Result<CommonSamples<'a>> {
    let a = grid(input)?;
    let b = grid(output)?;
    let a_trigger = input.metadata.trigger_time.is_some();
    let b_trigger = output.metadata.trigger_time.is_some();
    ensure!(
        a_trigger == b_trigger,
        tr!(
            "Nur ein Kanal hat einen UTC-Trigger. Eine gemeinsame Zeitbasis ist nicht nachweisbar.",
            "Only one channel has a UTC trigger. A common time base cannot be established."
        )
    );
    let offset = trigger_time_offset(input, output)?;
    let b_start = b.start + offset;
    let shift = ((b_start - a.start) / a.step).round();
    ensure!(
        shift.is_finite() && shift >= -(output.len() as f64) && shift <= input.len() as f64,
        tr!("Kanäle überlappen sich nicht ausreichend", "Channels do not overlap sufficiently")
    );
    let input_start = shift.max(0.0) as usize;
    let output_start = (-shift).max(0.0) as usize;
    let count = (input.len() - input_start).min(output.len() - output_start);
    ensure!(
        count >= 2,
        tr!("Kanäle überlappen sich nicht ausreichend", "Channels do not overlap sufficiently")
    );
    let mut previous = (f64::NEG_INFINITY, f64::NEG_INFINITY);
    ensure!(
        (a.step - b.step).abs() <= a.step * 1e-6
            && (0..count).all(|index| {
                let timestamps = (input.x_at(input_start + index), output.x_at(output_start + index) + offset);
                let aligned = timestamps.0 > previous.0 && timestamps.1 > previous.1 && time_matches(timestamps.0, timestamps.1, a.step);
                previous = timestamps;
                aligned
            }),
        tr!(
            "Die Kanäle brauchen ein gemeinsames Zeitraster. Die Analyse interpoliert und korrigiert die Abtastrate nicht.",
            "The channels need a common sample grid. This analysis does not interpolate or override sample rates."
        )
    );
    check_recorded_span(input, input_start, count)?;
    check_recorded_span(output, output_start, count)?;
    Ok(CommonSamples {
        input: &input.values[input_start..input_start + count],
        output: &output.values[output_start..output_start + count],
        fs: a.step.recip(),
        has_absolute_triggers: a_trigger,
    })
}

#[derive(Clone, Copy, Default)]
struct SpectralSum {
    input: f64,
    output: f64,
    cross: C64,
}

pub fn estimate(input: &Channel, output: &Channel, settings: Settings) -> Result<TransferSpectrum> {
    let common = common_samples(input, output)?;
    let n = settings.segment_len;
    ensure!(
        n >= 8 && n <= common.input.len(),
        tr!(
            "Die Segmentlänge muss zwischen 8 und der Zahl gemeinsamer Samples liegen.",
            "The segment length must be between 8 and the number of common samples."
        )
    );
    ensure!(
        (0.0..100.0).contains(&settings.overlap_pct),
        tr!(
            "Überlappung muss zwischen 0 und unter 100 % liegen.",
            "Overlap must be at least 0 and below 100%."
        )
    );
    let overlap_samples = ((n as f64 * settings.overlap_pct / 100.0).floor() as usize).min(n - 1);
    let step = n - overlap_samples;
    let count = (common.input.len() - n) / step + 1;
    ensure!(
        count >= 2,
        tr!(
            "Für Kohärenz sind mindestens zwei Welch-Segmente nötig. Segmentlänge reduzieren.",
            "Coherence needs at least two Welch segments. Reduce the segment length."
        )
    );

    ensure!(
        common.input[1..].iter().any(|&value| value != common.input[0]),
        tr!(
            "Frequenzgang ist für einen konstanten Eingang nicht definiert.",
            "Frequency response is undefined for a constant input."
        )
    );
    let window = settings.window.coefficients(n);
    let energy = window.iter().map(|value| value * value).sum::<f64>();
    let nyquist = n / 2;
    let mut bins = vec![SpectralSum::default(); nyquist + 1];
    let fft = FftPlanner::new().plan_fft_forward(n);
    let mut scratch = vec![C64::default(); fft.get_inplace_scratch_len()];
    let mut in_fft = vec![C64::default(); n];
    let mut out_fft = vec![C64::default(); n];

    for start in (0..=common.input.len() - n).step_by(step) {
        let x = &common.input[start..start + n];
        let y = &common.output[start..start + n];
        let mean_delta = |samples: &[f64]| samples.iter().map(|value| value - samples[0]).sum::<f64>() / n as f64;
        let mean_x = mean_delta(x);
        let mean_y = mean_delta(y);
        for (i, &weight) in window.iter().enumerate() {
            in_fft[i] = C64::new(((x[i] - x[0]) - mean_x) * weight, 0.0);
            out_fft[i] = C64::new(((y[i] - y[0]) - mean_y) * weight, 0.0);
        }
        fft.process_with_scratch(&mut in_fft, &mut scratch);
        fft.process_with_scratch(&mut out_fft, &mut scratch);
        for ((bin, x), y) in bins.iter_mut().zip(&in_fft).zip(&out_fft) {
            bin.input += x.norm_sqr();
            bin.output += y.norm_sqr();
            bin.cross += x.conj() * y;
        }
    }

    let scale = common.fs.recip() / energy / count as f64;
    ensure!(
        scale.is_finite()
            && scale > 0.0
            && bins
                .iter()
                .all(|bin| bin.input.is_finite() && bin.output.is_finite() && bin.cross.re.is_finite() && bin.cross.im.is_finite()),
        tr!(
            "Welch-Spektren liegen außerhalb des darstellbaren Wertebereichs",
            "Welch spectra exceed the representable range"
        )
    );
    // Ignore bins at numerical noise level relative to the strongest excited bin.
    let noise_floor = |power: fn(&SpectralSum) -> f64| bins.iter().skip(1).map(power).fold(0.0, f64::max) * f64::EPSILON;
    let input_floor = noise_floor(|bin| bin.input);
    let output_floor = noise_floor(|bin| bin.output);
    ensure!(
        bins.iter().skip(1).any(|bin| bin.input > input_floor),
        tr!(
            "Die Welch-Segmente enthalten keine auswertbare Anregung.",
            "The Welch segments contain no usable input excitation."
        )
    );

    let mut cross_density = Vec::with_capacity(bins.len());
    let mut h1 = Vec::with_capacity(bins.len());
    let mut coherence = Vec::with_capacity(bins.len());
    for (index, bin) in bins.iter().enumerate() {
        let one_sided = if index == 0 || (index == nyquist && n.is_multiple_of(2)) { 1.0 } else { 2.0 };
        let density = bin.cross * (scale * one_sided);
        ensure!(
            density.re.is_finite() && density.im.is_finite() && density.norm().is_finite(),
            "Cross density exceeds the representable range"
        );
        cross_density.push(density);
        let excited = index != 0 && bin.input > input_floor;
        h1.push(if excited {
            let response = bin.cross / bin.input;
            ensure!(response.norm().is_finite(), "H1 exceeds the representable range");
            response
        } else {
            C64::new(f64::NAN, f64::NAN)
        });
        coherence.push(if excited && bin.output > output_floor {
            let normalized = bin.cross / bin.input.sqrt() / bin.output.sqrt();
            let squared = normalized.norm_sqr();
            ensure!(squared.is_finite(), "Coherence exceeds the representable range");
            squared.min(1.0)
        } else {
            f64::NAN
        });
    }

    Ok(TransferSpectrum {
        frequencies: (0..=nyquist).map(|k| k as f64 / n as f64 * common.fs).collect(),
        cross_density,
        h1,
        coherence,
        common_samples: common.input.len(),
        sample_rate: common.fs,
        segments: count,
        overlap_samples,
        has_absolute_triggers: common.has_absolute_triggers,
    })
}

pub fn analysis(input: &Channel, output: &Channel, settings: Settings) -> Result<AnalysisOutput> {
    let spectra = estimate(input, output, settings)?;
    let pair = format!("{} → {}", input.name, output.name);
    let title = tr!(
        "Frequenzgang H1, Kreuzspektrum und Kohärenz",
        "H1 frequency response, cross spectrum and coherence"
    );
    let mut result = AnalysisOutput::new(tr!("Frequenzbereich", "Frequency domain"), title, pair);
    result.tables.push(Table::key_values(
        tr!("Welch-Einstellungen", "Welch settings"),
        vec![
            (tr!("Eingang", "Input"), input.name.clone().into(), ""),
            (tr!("Ausgang", "Output"), output.name.clone().into(), ""),
            (tr!("Abtastrate", "Sample rate"), spectra.sample_rate.into(), "Hz"),
            (tr!("Gemeinsame Samples", "Common samples"), spectra.common_samples.into(), ""),
            (tr!("Fenster", "Window"), settings.window.name().into(), ""),
            (tr!("Segmentlänge", "Segment length"), settings.segment_len.into(), ""),
            (tr!("Überlappung (Samples)", "Overlap (samples)"), spectra.overlap_samples.into(), ""),
            (tr!("Gemittelte Segmente", "Averaged segments"), spectra.segments.into(), ""),
            (
                tr!("Frequenzauflösung", "Frequency resolution"),
                (spectra.sample_rate / settings.segment_len as f64).into(),
                "Hz",
            ),
        ],
    ));
    result.summary.push(
        if spectra.has_absolute_triggers {
            tr!(
                "Ausrichtung anhand der Kanaltrigger und übereinstimmender Stützstellen; kein Nachweis einer Hardwaresynchronisation.",
                "Aligned by channel triggers and matching sample times; this does not verify hardware synchronization."
            )
        } else {
            tr!(
                "Keine UTC-Trigger: gemeinsame relative Zeitbasis der Kanäle vorausgesetzt.",
                "No UTC triggers: the channels are assumed to share the same relative clock."
            )
        }
        .into(),
    );
    result.summary.push(
        tr!(
            "H1 = Sxy/Sxx; Phase in Grad (−180 bis 180). H1 und Kohärenz sind bei DC und bei fehlender Anregung nicht aussagekräftig.",
            "H1 = Sxy/Sxx; phase in degrees (−180 to 180). H1 and coherence are undefined at DC or without input excitation."
        )
        .into(),
    );

    let unit_or = |channel: &Channel| if channel.unit.is_empty() { "1".into() } else { channel.unit.clone() };
    let input_unit = unit_or(input);
    let output_unit = unit_or(output);
    let ratio = if input_unit == output_unit {
        "1".into()
    } else {
        format!("{output_unit}/{input_unit}")
    };
    let cross_unit = format!("{input_unit}·{output_unit}/Hz");
    let gain = spectra.h1.iter().map(|value| value.norm()).collect::<Vec<_>>();
    let phase = spectra
        .h1
        .iter()
        .map(|value| if value.norm() > 0.0 { value.arg().to_degrees() } else { f64::NAN })
        .collect::<Vec<_>>();
    let cross_abs = spectra.cross_density.iter().map(|value| value.norm()).collect::<Vec<_>>();
    let frequency_label = tr!("Frequenz [Hz]", "Frequency [Hz]");
    for (label, y_label, values) in [
        (tr!("Betrag H1", "H1 magnitude"), format!("|H1| [{ratio}]"), &gain),
        (tr!("Phase H1", "H1 phase"), tr!("Phase [°]", "Phase [°]").into(), &phase),
        (tr!("Kohärenz", "Coherence"), "γ² [0–1]".into(), &spectra.coherence),
        (
            tr!("Kreuzleistungsdichte", "Cross spectral density"),
            format!("|Sxy| [{cross_unit}]"),
            &cross_abs,
        ),
    ] {
        let (x, y) = dsp::decimate_minmax(&spectra.frequencies, values, 5000);
        result
            .plots
            .push(PlotSpec::xy(label, frequency_label, y_label, vec![Series::line(label, x, y)]));
    }
    result.data.push(DataBlock {
        name: tr!("Frequenzgang", "Frequency response").into(),
        columns: vec![
            (frequency_label.into(), spectra.frequencies),
            (format!("|H1| [{ratio}]"), gain),
            (tr!("Phase H1 [°]", "H1 phase [°]").into(), phase),
            (tr!("Kohärenz γ²", "Coherence γ²").into(), spectra.coherence),
            (format!("|Sxy| [{cross_unit}]"), cross_abs),
            (format!("Re Sxy [{cross_unit}]"), spectra.cross_density.iter().map(|value| value.re).collect()),
            (format!("Im Sxy [{cross_unit}]"), spectra.cross_density.iter().map(|value| value.im).collect()),
        ],
        chart: false,
        log_y: false,
    });
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    const FS: f64 = 128.0;
    const SEGMENT: usize = 64;
    const SETTINGS: Settings = Settings {
        segment_len: SEGMENT,
        overlap_pct: 50.0,
        window: Window::Rectangular,
    };

    fn channel(name: &str, values: Vec<f64>) -> Channel {
        Channel {
            name: name.into(),
            unit: "V".into(),
            comment: String::new(),
            values,
            x: XAxis::Uniform { dx: FS.recip(), x0: 0.0 },
            x_is_time: true,
            x_unit: "s".into(),
            source_x_unit: "s".into(),
            metadata: Default::default(),
        }
    }

    fn sine(samples: usize) -> Vec<f64> {
        (0..samples).map(|i| (TAU * (i % 8) as f64 / 8.0).sin()).collect()
    }

    #[test]
    fn known_gain_phase_and_onesided_density() {
        let input = channel("input", sine(160));
        let output = channel("output", (0..160).map(|i| 2.0 * (TAU * ((i + 6) % 8) as f64 / 8.0).sin()).collect());
        let res = estimate(&input, &output, SETTINGS).unwrap();
        assert_eq!(res.segments, 4);
        assert_eq!(res.overlap_samples, SEGMENT / 2);
        let k = 8;
        assert_eq!(res.frequencies[k], 16.0);
        assert!((res.h1[k].norm() - 2.0).abs() < 1e-12);
        assert!((res.h1[k].arg().to_degrees() + 90.0).abs() < 1e-12);
        assert!((res.cross_density[k].im + 0.5).abs() < 1e-12);
        assert!((res.coherence[k] - 1.0).abs() < 1e-12);
        assert!(res.h1[k + 1].re.is_nan());
        assert!(res.coherence[k + 1].is_nan());
    }

    #[test]
    fn incoherent_segments_cancel_the_cross_average_before_normalizing() {
        let input = channel("input", sine(SEGMENT * 4));
        let output = channel(
            "output",
            input
                .values
                .iter()
                .enumerate()
                .map(|(i, value)| if (i / SEGMENT).is_multiple_of(2) { *value } else { -*value })
                .collect(),
        );
        let res = estimate(
            &input,
            &output,
            Settings {
                overlap_pct: 0.0,
                window: Window::Hann,
                ..SETTINGS
            },
        )
        .unwrap();
        assert!(res.h1[8].norm() < 1e-12);
        assert!(res.cross_density[8].norm() < 1e-12);
        assert!(res.coherence[8] < 1e-12);
    }

    #[test]
    fn align_integral_sample_shift_using_recorded_triggers() {
        let mut input = channel("input", sine(160));
        input.metadata.trigger_time = Some("2026-01-01T00:00:00Z".into());
        let mut output = channel("output", input.values[32..].iter().map(|v| 3.0 * v).collect());
        output.metadata.trigger_time = Some("2026-01-01T00:00:00.250Z".into());
        output.x = XAxis::Explicit((0..output.len()).map(|i| i as f64 / FS).collect());
        let res = estimate(&input, &output, SETTINGS).unwrap();
        assert_eq!(res.common_samples, 128);
        assert!(res.has_absolute_triggers);
        assert!((res.h1[8].re - 3.0).abs() < 1e-12);
        assert!(res.h1[8].im.abs() < 1e-12);
        output.metadata.trigger_time = None;
        assert!(estimate(&input, &output, SETTINGS).is_err());
    }

    #[test]
    fn reject_phase_shifting_resampling_and_missing_data() {
        let input = channel("input", sine(160));
        let mut output = input.clone();
        output.x = XAxis::Uniform { dx: FS.recip(), x0: 0.5 / FS };
        assert!(estimate(&input, &output, SETTINGS).is_err());
        output.x = XAxis::Uniform { dx: 2.0 / FS, x0: 0.0 };
        assert!(estimate(&input, &output, SETTINGS).is_err());
        output.x = XAxis::Explicit((0..output.len()).map(|i| (i + usize::from(i > 64)) as f64 / FS).collect());
        assert!(estimate(&input, &output, SETTINGS).is_err());
        output.x = input.x.clone();
        output.values[1] = f64::NAN;
        assert!(estimate(&input, &output, SETTINGS).is_err());

        let short = channel("short", sine(SEGMENT));
        assert!(estimate(&short, &short, SETTINGS).is_err());
    }
}
