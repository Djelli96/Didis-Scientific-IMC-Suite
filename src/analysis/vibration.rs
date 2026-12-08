//! Schwingungsdiagnose: Integration a → v → s mit korrekten Einheiten,
//! Hüllkurvenspektrum mit Wälzlager-Schadfrequenzen und Ordnungsanalyse
//! (konstante Drehzahl oder winkelsynchrones Resampling über einen Tachokanal).

use anyhow::{Result, bail, ensure};

use crate::dsp::{self, filter, hilbert, integrate, window::Window};
use crate::report::{AnalysisOutput, DataBlock, PlotSpec, Series, SeriesStyle, Table, Value, fmt_num};

use super::quantity::{Quantity, classify};
use super::{Signal, events, frequency, time_series_plot};

/// Beschleunigung (m/s²), Geschwindigkeit (mm/s) und Weg (µm) aus einem Schwingungskanal.
pub struct Kinematics {
    pub accel: Option<Vec<f64>>,
    pub velocity: Vec<f64>,
    pub displacement: Vec<f64>,
}

/// Integriert einen Beschleunigungs- oder Geschwindigkeitskanal im Band [f_low, f_high].
pub fn kinematics(sig: &Signal, f_low: f64, f_high: f64) -> Result<Kinematics> {
    let (q, factor, _) = classify(&sig.unit);
    let f_high = f_high.min(0.95 * sig.fs / 2.0);
    ensure!(
        f_low > 0.0 && f_low < f_high,
        tr_fmt!("Ungültiges Frequenzband {f_low}–{f_high} Hz", "Invalid frequency band {f_low}–{f_high} Hz")
    );
    match q {
        Quantity::Acceleration => {
            let a: Vec<f64> = sig.values.iter().map(|v| v * factor).collect();
            let v = integrate::integrate_frequency_domain(&a, sig.fs, f_low, f_high);
            let s = integrate::integrate_frequency_domain(&v, sig.fs, f_low, f_high);
            Ok(Kinematics {
                accel: Some(super::norms::band_limit(&a, sig.fs, f_low, f_high)),
                velocity: v.iter().map(|x| x * 1e3).collect(),
                displacement: s.iter().map(|x| x * 1e6).collect(),
            })
        }
        Quantity::Velocity => {
            let v: Vec<f64> = sig.values.iter().map(|v| v * factor).collect();
            let s = integrate::integrate_frequency_domain(&v, sig.fs, f_low, f_high);
            Ok(Kinematics {
                accel: None,
                velocity: super::norms::band_limit(&v, sig.fs, f_low, f_high).iter().map(|x| x * 1e3).collect(),
                displacement: s.iter().map(|x| x * 1e6).collect(),
            })
        }
        _ => bail!(tr_fmt!(
            "Integration braucht einen Beschleunigungs- (g, m/s²) oder Geschwindigkeitskanal (mm/s, m/s). \
             '{}' hat die Einheit '{}'.",
            "Integration requires an acceleration channel (g, m/s²) or velocity channel (mm/s, m/s). Channel '{}' has unit '{}'.",
            sig.name,
            sig.unit
        )),
    }
}

pub fn integration_analysis(sig: &Signal, f_low: f64, f_high: f64) -> Result<AnalysisOutput> {
    let k = kinematics(sig, f_low, f_high)?;
    let mut out = AnalysisOutput::new(
        tr!("Schwingungsanalyse", "Vibration analysis"),
        tr!("Beschleunigung, Geschwindigkeit, Weg", "Acceleration, velocity, displacement"),
        sig.label(),
    );
    let mut t = Table::new(
        tr!("Kennwerte", "Metrics"),
        &[
            tr!("Größe", "Quantity"),
            tr!("Effektivwert", "RMS"),
            tr!("Spitze", "Peak"),
            tr!("Spitze-Spitze", "Peak to peak"),
            tr!("Einheit", "Unit"),
        ],
    );
    // Kennwerte nur im eingeschwungenen Bereich (Ränder sind durch das Fenster gedämpft)
    let row = |name: &str, x: &[f64], u: &str| {
        let x = integrate::steady_slice(x);
        let (lo, hi) = dsp::min_max(x);
        vec![
            Value::Text(name.into()),
            dsp::rms(x).into(),
            dsp::max_abs(x).into(),
            (hi - lo).into(),
            Value::Text(u.into()),
        ]
    };
    if let Some(a) = &k.accel {
        t.push(row(tr!("Beschleunigung a", "Acceleration a"), a, "m/s²"));
        t.push(row(
            tr!("Beschleunigung a", "Acceleration a"),
            &a.iter().map(|v| v / super::quantity::G0).collect::<Vec<_>>(),
            "g",
        ));
    }
    t.push(row(tr!("Schwinggeschwindigkeit v", "Vibration velocity v"), &k.velocity, "mm/s"));
    t.push(row(tr!("Schwingweg s", "Vibration displacement s"), &k.displacement, "µm"));
    out.tables.push(t.with_note(tr_fmt!(
        "Integration im Frequenzbereich, Band {}–{} Hz. Eingangseinheit '{}' wurde in SI umgerechnet.",
        "Frequency-domain integration over {}–{} Hz. Input unit '{}' was converted to SI.",
        fmt_num(f_low),
        fmt_num(f_high.min(0.95 * sig.fs / 2.0)),
        sig.unit
    )));
    out.summary.push(tr_fmt!(
        "v_RMS = {} mm/s, s_Spitze-Spitze = {} µm",
        "v_RMS = {} mm/s, peak-to-peak displacement = {} µm",
        fmt_num(dsp::rms(integrate::steady_slice(&k.velocity))),
        fmt_num({
            let (lo, hi) = dsp::min_max(integrate::steady_slice(&k.displacement));
            hi - lo
        })
    ));
    let mk = |name: &str, unit: &str, v: Vec<f64>| Signal {
        name: name.into(),
        unit: unit.into(),
        values: v,
        ..sig.clone()
    };
    let vs = mk("v", "mm/s", k.velocity);
    let ss = mk("s", "µm", k.displacement);
    out.plots.push(PlotSpec::xy(
        tr_fmt!("Schwinggeschwindigkeit – {}", "Vibration velocity – {}", sig.name),
        tr!("Zeit [s]", "Time [s]"),
        "v [mm/s]",
        vec![time_series_plot(&vs, 4000)],
    ));
    out.plots.push(PlotSpec::xy(
        tr_fmt!("Schwingweg – {}", "Vibration displacement – {}", sig.name),
        tr!("Zeit [s]", "Time [s]"),
        "s [µm]",
        vec![time_series_plot(&ss, 4000)],
    ));
    Ok(out)
}

/// Wälzlager-Geometrie.
#[derive(Clone, Copy, Debug)]
pub struct BearingGeometry {
    pub rolling_elements: f64,
    /// Wälzkörperdurchmesser
    pub ball_diameter: f64,
    /// Teilkreisdurchmesser
    pub pitch_diameter: f64,
    /// Druckwinkel in Grad
    pub contact_angle_deg: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct BearingFrequencies {
    /// Käfig
    pub ftf: f64,
    /// Außenring-Überrollfrequenz
    pub bpfo: f64,
    /// Innenring-Überrollfrequenz
    pub bpfi: f64,
    /// Wälzkörper-Spinfrequenz (2·BSF = Überrollung eines Wälzkörperschadens)
    pub bsf: f64,
}

impl BearingGeometry {
    pub fn frequencies(&self, shaft_hz: f64) -> Result<BearingFrequencies> {
        ensure!(
            self.rolling_elements.is_finite()
                && self.rolling_elements > 0.0
                && self.ball_diameter.is_finite()
                && self.ball_diameter > 0.0
                && self.pitch_diameter.is_finite()
                && self.pitch_diameter > self.ball_diameter
                && (0.0..90.0).contains(&self.contact_angle_deg),
            tr!(
                "Ungültige Lagergeometrie: Z > 0, D > d > 0 und 0° ≤ α < 90° erforderlich",
                "Invalid bearing geometry: requires Z > 0, D > d > 0, and 0° ≤ α < 90°"
            )
        );
        let r = self.ball_diameter / self.pitch_diameter * self.contact_angle_deg.to_radians().cos();
        let z = self.rolling_elements;
        Ok(BearingFrequencies {
            ftf: shaft_hz / 2.0 * (1.0 - r),
            bpfo: z * shaft_hz / 2.0 * (1.0 - r),
            bpfi: z * shaft_hz / 2.0 * (1.0 + r),
            bsf: self.pitch_diameter / (2.0 * self.ball_diameter) * shaft_hz * (1.0 - r * r),
        })
    }
}

/// Hüllkurvenspektrum (Envelope): Bandpass um die angeregte Resonanz → Hilbert-Hüllkurve
/// → Spektrum. Lagerschäden erscheinen als Linien bei BPFO/BPFI/BSF und Vielfachen.
pub fn envelope_spectrum(sig: &Signal, band: (f64, f64), shaft_hz: Option<f64>, bearing: Option<BearingGeometry>) -> Result<AnalysisOutput> {
    let (f1, f2) = band;
    ensure!(
        f1 > 0.0 && f2 > f1 && f2 < sig.fs / 2.0,
        tr_fmt!(
            "Bandpass {f1}–{f2} Hz muss unterhalb Nyquist ({} Hz) liegen",
            "Passband {f1}–{f2} Hz must lie below Nyquist ({} Hz)",
            sig.fs / 2.0
        )
    );
    let xf = filter::bandpass(&sig.values, sig.fs, f1, f2, 4)?;
    let env = dsp::detrend_constant(&hilbert::envelope(&xf));
    let sp = frequency::spectrum(&env, sig.fs, Window::Hann, 0);
    // nur bis zur oberen Bandgrenze sinnvoll (Hüllkurve ist schmalbandig)
    let fmax = (f2 - f1).min(sig.fs / 2.0);
    let keep = sp.freq.iter().take_while(|f| **f <= fmax).count().min(sp.freq.len()).min(sp.amp.len());
    ensure!(
        keep >= 2,
        tr!(
            "Das Hüllkurvenspektrum enthält im gewählten Band zu wenige Frequenzpunkte",
            "The envelope spectrum has too few frequency bins in the selected band"
        )
    );
    let freq = sp.freq[..keep].to_vec();
    let amp = sp.amp[..keep].to_vec();
    let u = sig.unit.as_str();

    let mut out = AnalysisOutput::new(
        tr!("Schwingungsanalyse", "Vibration analysis"),
        tr!("Hüllkurvenspektrum (Wälzlagerdiagnose)", "Envelope spectrum (bearing diagnostics)"),
        sig.label(),
    );
    let mut vlines = Vec::new();
    let mut kv = vec![
        ("Bandpass", Value::Text(format!("{}–{} Hz", fmt_num(f1), fmt_num(f2))), ""),
        (tr!("Frequenzauflösung", "Frequency resolution"), sp.df.into(), "Hz"),
        (
            tr!("Dominante Hüllkurvenfrequenz", "Dominant envelope frequency"),
            sp.dominant_freq.into(),
            "Hz",
        ),
        ("Amplitude", sp.dominant_amp.into(), u),
    ];
    if let Some(fr) = shaft_hz {
        kv.push((tr!("Drehfrequenz", "Rotational frequency"), fr.into(), "Hz"));
    }
    out.tables.push(Table::key_values(tr!("Hüllkurve", "Envelope"), kv));

    if let (Some(fr), Some(geo)) = (shaft_hz, bearing) {
        let bf = geo.frequencies(fr)?;
        // Untergrund: Median des Hüllkurvenspektrums
        let mut sorted = amp.clone();
        sorted.sort_by(|a, b| a.total_cmp(b));
        let floor = sorted[sorted.len() / 2].max(1e-300);
        let mut t = Table::new(
            tr!("Lager-Schadfrequenzen", "Bearing fault frequencies"),
            &[
                tr!("Komponente", "Component"),
                tr!("Ordnung", "Order"),
                tr!("Erwartet [Hz]", "Expected [Hz]"),
                tr!("Gefunden [Hz]", "Detected [Hz]"),
                &format!("Amplitude [{u}]"),
                tr!("Abstand zum Untergrund [dB]", "Level above noise floor [dB]"),
            ],
        );
        let comps = [
            (tr!("Käfig (FTF)", "Cage (FTF)"), bf.ftf),
            (tr!("Außenring (BPFO)", "Outer race (BPFO)"), bf.bpfo),
            (tr!("Innenring (BPFI)", "Inner race (BPFI)"), bf.bpfi),
            (tr!("Wälzkörper (2·BSF)", "Rolling element (2·BSF)"), 2.0 * bf.bsf),
        ];
        let mut hits = Vec::new();
        for (name, f) in comps {
            for h in 1..=3 {
                let target = f * h as f64;
                if target > fmax {
                    break;
                }
                let tol = (0.02 * target).max(2.0 * sp.df);
                if let Some((i, _)) = freq
                    .iter()
                    .enumerate()
                    .filter(|(_, x)| (**x - target).abs() <= tol)
                    .max_by(|a, b| amp[a.0].total_cmp(&amp[b.0]))
                {
                    let db = 20.0 * (amp[i] / floor).log10();
                    t.push(vec![name.into(), h.into(), target.into(), freq[i].into(), amp[i].into(), db.into()]);
                    if h == 1 && db > 10.0 {
                        hits.push(tr_fmt!("{name} ({} dB über Untergrund)", "{name} ({} dB above noise floor)", fmt_num(db)));
                    }
                }
            }
            vlines.push((f, name.split(' ').next().unwrap_or(name).to_string()));
        }
        out.tables.push(t.with_note(tr_fmt!(
            "Lagergeometrie: Z = {}, d = {}, D = {}, α = {}°. Toleranz ±2 %.",
            "Bearing geometry: Z = {}, d = {}, D = {}, α = {}°. Tolerance ±2%.",
            fmt_num(geo.rolling_elements),
            fmt_num(geo.ball_diameter),
            fmt_num(geo.pitch_diameter),
            fmt_num(geo.contact_angle_deg)
        )));
        out.summary.push(if hits.is_empty() {
            tr!(
                "Keine Lager-Schadfrequenz ragt deutlich (> 10 dB) aus dem Untergrund.",
                "No bearing fault frequency stands more than 10 dB above the noise floor."
            )
            .into()
        } else {
            tr_fmt!("Auffällig: {}.", "Notable peaks: {}.", hits.join(", "))
        });
    } else if let Some(fr) = shaft_hz {
        for h in 1..=5 {
            vlines.push((fr * h as f64, format!("{h}×")));
        }
    }
    out.plots.push(
        PlotSpec::xy(
            tr_fmt!("Hüllkurvenspektrum – {}", "Envelope spectrum – {}", sig.name),
            tr!("Frequenz [Hz]", "Frequency [Hz]"),
            format!("Amplitude [{u}]"),
            vec![Series::line(tr!("Hüllkurvenspektrum", "Envelope spectrum"), freq.clone(), amp.clone())],
        )
        .with_vlines(vlines),
    );
    out.data.push(DataBlock {
        name: tr!("Hüllkurvenspektrum", "Envelope spectrum").into(),
        columns: vec![(tr!("Frequenz [Hz]", "Frequency [Hz]").into(), freq), (format!("Amplitude [{u}]"), amp)],
        chart: true,
        log_y: false,
    });
    Ok(out)
}

/// Drehzahlquelle für die Ordnungsanalyse.
pub enum SpeedSource<'a> {
    /// konstante Drehzahl in 1/min
    Constant(f64),
    /// Tachosignal auf demselben Zeitraster wie das Schwingungssignal
    Tacho {
        values: &'a [f64],
        pulses_per_rev: f64,
        level: Option<f64>,
    },
}

// Two passes of the Butterworth suppress frequencies at the slowest angle-grid
// Nyquist limit, without shifting the phase seen by the tachometer.
const TRACK_FILTER_ORDER: usize = 8;
const TRACK_CUTOFF_FRACTION: f64 = 0.75;
const TRACK_PASSBAND_FRACTION: f64 = 0.8;

struct TrackedSweep {
    samples: Vec<f64>,
    edges: Vec<f64>,
    pulses_per_rev: f64,
    samples_per_rev: usize,
    fs: f64,
    mean_rpm: f64,
    min_rpm: f64,
    max_rpm: f64,
    cutoff_hz: Option<f64>,
    reliable_order: f64,
}

impl TrackedSweep {
    fn prepare(sig: &Signal, tacho: &[f64], pulses_per_rev: f64, level: Option<f64>, max_order: f64) -> Result<Self> {
        ensure!(
            pulses_per_rev.is_finite() && pulses_per_rev > 0.0,
            tr!(
                "Impulse pro Umdrehung müssen endlich und > 0 sein",
                "Pulses per revolution must be finite and > 0"
            )
        );
        let n = tacho.len().min(sig.values.len());
        let values = &sig.values[..n];
        let tacho = &tacho[..n];
        ensure!(
            values.iter().chain(tacho).all(|value| value.is_finite()),
            tr!(
                "Tacho und Schwingung dürfen keine ungültigen Werte enthalten",
                "Tachometer and vibration inputs must contain only finite samples"
            )
        );
        let (lo, hi) = dsp::min_max(tacho);
        ensure!(hi > lo, tr!("Tachokanal ist konstant", "The tachometer signal is constant"));
        let threshold = level.unwrap_or(lo * 0.5 + hi * 0.5);
        let span = hi - lo;
        ensure!(
            threshold.is_finite() && span.is_finite() && lo < threshold && threshold <= hi,
            tr!("Ungültige Tacheschwelle oder Signalspanne", "Invalid tachometer threshold or signal span")
        );
        let edges = events::rising_edges(tacho, threshold, 0.1 * span);
        ensure!(
            edges.len() >= 4,
            tr_fmt!(
                "Zu wenige Tachoimpulse ({}) – Schwelle prüfen",
                "Too few tachometer pulses ({}) – check the threshold",
                edges.len()
            )
        );

        let mut min_hz = f64::INFINITY;
        let mut max_hz = 0.0_f64;
        for pair in edges.windows(2) {
            let hz = sig.fs / (pair[1] - pair[0]) / pulses_per_rev;
            ensure!(
                hz.is_finite() && hz > 0.0,
                tr!("Ungültiger Abstand zwischen Tachoimpulsen", "Invalid interval between tachometer pulses")
            );
            min_hz = min_hz.min(hz);
            max_hz = max_hz.max(hz);
        }
        let revolutions = (edges.len() - 1) as f64 / pulses_per_rev;
        ensure!(
            revolutions.is_finite() && revolutions >= 2.0,
            tr!("Zu wenige Umdrehungen für eine Ordnungsanalyse", "Too few revolutions for order analysis")
        );
        let source_order = (sig.fs * 0.5) / max_hz;
        // Keep the requested orders below the filter transition even at peak
        // speed. Bound the total grid by the recorded time data (up to 2×)
        // rather than oversampling unboundedly.
        let wanted = max_order.min(source_order);
        let cutoff_needed = wanted * max_hz / TRACK_PASSBAND_FRACTION;
        let grid_needed = (cutoff_needed / min_hz) * (2.0 / TRACK_CUTOFF_FRACTION);
        let grid_budget = (2.0 * n as f64 / revolutions).floor();
        ensure!(
            grid_budget >= 2.0,
            tr!("Zu wenige Zeitwerte pro Umdrehung", "Too few recorded samples per revolution")
        );
        let samples_per_rev = (4.0 * wanted).max(grid_needed).ceil().clamp(16.0_f64.min(grid_budget), grid_budget) as usize;
        let grid_nyquist_hz = (samples_per_rev as f64 * 0.5) * min_hz;
        let cutoff_hz = (grid_nyquist_hz < sig.fs * 0.5).then_some(grid_nyquist_hz * TRACK_CUTOFF_FRACTION);
        let passband_order = cutoff_hz.map_or(source_order, |fc| TRACK_PASSBAND_FRACTION * fc / max_hz);
        let reliable_order = source_order.min(passband_order).min(samples_per_rev as f64 * 0.5);
        let filtered = cutoff_hz.map(|fc| filter::lowpass(values, sig.fs, fc, TRACK_FILTER_ORDER)).transpose()?;
        let values = filtered.as_deref().unwrap_or(values);

        let duration = (edges[edges.len() - 1] - edges[0]) / sig.fs;
        let count = (revolutions * samples_per_rev as f64).floor() as usize;
        let mut sweep = Self {
            samples: Vec::new(),
            edges,
            pulses_per_rev,
            samples_per_rev,
            fs: sig.fs,
            mean_rpm: 60.0 * revolutions / duration,
            min_rpm: 60.0 * min_hz,
            max_rpm: 60.0 * max_hz,
            cutoff_hz,
            reliable_order,
        };
        ensure!(
            sweep.mean_rpm.is_finite() && sweep.max_rpm.is_finite(),
            tr!(
                "Tachodrehzahl außerhalb des darstellbaren Bereichs",
                "Tachometer speed is outside the representable range"
            )
        );
        sweep.samples.try_reserve_exact(count)?;
        for j in 0..count {
            let pos = sweep.time_index(j as f64 / samples_per_rev as f64);
            let i = (pos.floor() as usize).min(n - 2);
            let weight = pos - i as f64;
            let value = values[i] * (1.0 - weight) + values[i + 1] * weight;
            ensure!(
                value.is_finite(),
                tr!("Vorfilterung erzeugte einen ungültigen Wert", "Prefiltering produced a non-finite value")
            );
            sweep.samples.push(value);
        }
        Ok(sweep)
    }

    fn time_index(&self, revolutions: f64) -> f64 {
        let last = self.edges.len() - 1;
        let pulse = (revolutions * self.pulses_per_rev).min(last as f64);
        let i = (pulse.floor() as usize).min(last - 1);
        self.edges[i] + (pulse - i as f64) * (self.edges[i + 1] - self.edges[i])
    }

    fn add_speed_map(&self, out: &mut AnalysisOutput, unit: &str, max_order: f64) {
        const REVS_PER_WINDOW: usize = 4;
        const MAX_SPEED_BINS: usize = 24;
        let window_len = REVS_PER_WINDOW * self.samples_per_rev;
        let order_count = ((max_order * REVS_PER_WINDOW as f64).floor() as usize + 1).min(window_len / 2 + 1);
        if self.samples.len() < window_len + window_len / 2 || order_count < 2 {
            return;
        }
        let windows = 0..=self.samples.len() - window_len;
        let rpm: Vec<_> = windows
            .clone()
            .step_by(window_len / 2)
            .map(|start| {
                let first = start as f64 / self.samples_per_rev as f64;
                let last = first + REVS_PER_WINDOW as f64;
                (REVS_PER_WINDOW as f64 / (self.time_index(last) - self.time_index(first))) * self.fs * 60.0
            })
            .collect();
        let (min_rpm, max_rpm) = dsp::min_max(&rpm);
        // No artificial speed map for a steady-speed capture or small
        // tachometer quantisation jitter.
        if !max_rpm.is_finite() || max_rpm - min_rpm <= 0.005 * max_rpm {
            return;
        }

        let bins = rpm.len().min(MAX_SPEED_BINS);
        let step = (max_rpm - min_rpm) / bins as f64;
        let speed_centers: Vec<_> = (0..bins).map(|i| min_rpm + (i as f64 + 0.5) * step).collect();
        let orders: Vec<_> = (0..order_count).map(|i| i as f64 / REVS_PER_WINDOW as f64).collect();
        let mut counts = vec![0usize; bins];
        let mut values = vec![vec![0.0; order_count]; bins];
        let window = Window::Hann.coefficients(window_len);
        let window_sum = window.iter().sum::<f64>();
        let fft = rustfft::FftPlanner::new().plan_fft_forward(window_len);
        let mut buffer = vec![dsp::fft::C64::default(); window_len];
        let mut scratch = vec![dsp::fft::C64::default(); fft.get_inplace_scratch_len()];
        for (start, rpm) in windows.step_by(window_len / 2).zip(rpm) {
            let bin = (((rpm - min_rpm) / step) as usize).min(bins - 1);
            let samples = &self.samples[start..start + window_len];
            let mean = dsp::mean(samples);
            for ((output, &sample), &weight) in buffer.iter_mut().zip(samples).zip(&window) {
                *output = dsp::fft::C64::new((sample - mean) * weight, 0.0);
            }
            fft.process_with_scratch(&mut buffer, &mut scratch);
            counts[bin] += 1;
            for (k, (value, coefficient)) in values[bin].iter_mut().zip(&buffer).enumerate() {
                let factor = if k == 0 || k == window_len / 2 { 1.0 } else { 2.0 };
                let amplitude = factor * coefficient.norm() / window_sum;
                *value += (amplitude - *value) / counts[bin] as f64;
            }
        }
        let name = tr!("Ordnungskarte über Drehzahl", "Order map over rotational speed");
        let mut table = Table::new(
            tr!("Drehzahlklassen", "Speed bins"),
            &[tr!("Klassenmitte [1/min]", "Bin center [rpm]"), tr!("Fenster", "Windows")],
        );
        for ((row, &count), &speed) in values.iter_mut().zip(&counts).zip(&speed_centers) {
            if count == 0 {
                row.fill(f64::NAN);
            }
            table.push(vec![speed.into(), count.into()]);
        }
        out.tables.push(table.with_note(tr!(
            "Hann-Fenster über 4 Umdrehungen, 50 % Überlappung. Mittlere Drehzahl je Fenster, Amplituden je Klasse gemittelt. Leere Klassen bleiben leer.",
            "Hann windows spanning 4 revolutions with 50% overlap. Mean speed per window, amplitudes averaged per bin. Unobserved bins remain empty."
        )));
        let mut speed_values = Vec::new();
        let mut order_values = Vec::new();
        let mut amplitudes = Vec::new();
        for ((row, &count), &speed) in values.iter().zip(&counts).zip(&speed_centers) {
            if count > 0 {
                speed_values.extend(std::iter::repeat_n(speed, orders.len()));
                order_values.extend_from_slice(&orders);
                amplitudes.extend_from_slice(row);
            }
        }
        let amplitude_label = format!("Amplitude [{unit}]");
        out.data.push(DataBlock {
            name: name.into(),
            columns: vec![
                (tr!("Drehzahl [1/min]", "Rotational speed [rpm]").into(), speed_values),
                (tr!("Ordnung", "Order").into(), order_values),
                (amplitude_label.clone(), amplitudes),
            ],
            chart: false,
            log_y: false,
        });
        out.plots.push(PlotSpec::Heatmap {
            title: name.into(),
            x_label: tr!("Ordnung", "Order").into(),
            y_label: tr!("Drehzahl [1/min]", "Rotational speed [rpm]").into(),
            z_label: amplitude_label,
            x: orders,
            y: speed_centers,
            z: values,
            log_y: false,
        });
    }
}

/// Ordnungsspektrum. Bei Tacho: winkelsynchrones Resampling (Order Tracking), damit
/// Ordnungslinien auch bei schwankender Drehzahl scharf bleiben.
pub fn order_analysis(sig: &Signal, speed: SpeedSource, max_order: f64) -> Result<AnalysisOutput> {
    ensure!(
        sig.values.len() >= 4,
        tr!("Zu wenige Werte für eine Ordnungsanalyse", "Too few samples for order analysis")
    );
    ensure!(
        max_order.is_finite() && max_order > 0.0,
        tr!("Maximale Ordnung muss endlich und > 0 sein", "Maximum order must be finite and > 0")
    );
    ensure!(
        sig.fs.is_finite() && sig.fs > 0.0,
        tr!("Ungültige Abtastrate für die Ordnungsanalyse", "Invalid sample rate for order analysis")
    );
    let u = sig.unit.as_str();
    let mut tracked = None;
    let (orders, amp, mean_rpm, method, shown_order) = match speed {
        SpeedSource::Constant(rpm) => {
            ensure!(
                rpm.is_finite() && rpm > 0.0,
                tr!("Drehzahl muss endlich und > 0 sein", "Rotational speed must be finite and > 0")
            );
            let fr = rpm / 60.0;
            let sp = frequency::spectrum(&sig.values, sig.fs, Window::FlatTop, 0);
            let o: Vec<f64> = sp.freq.iter().map(|f| f / fr).collect();
            (
                o,
                sp.amp,
                rpm,
                tr!(
                    "konstante Drehzahl (Frequenz / Drehfrequenz)",
                    "constant speed (frequency / rotational frequency)"
                )
                .to_string(),
                max_order.min((sig.fs * 0.5) / fr),
            )
        }
        SpeedSource::Tacho { values, pulses_per_rev, level } => {
            let sweep = TrackedSweep::prepare(sig, values, pulses_per_rev, level, max_order)?;
            let spr = sweep.samples_per_rev;
            let sp = frequency::spectrum(&sweep.samples, spr as f64, Window::FlatTop, 0);
            let result = (
                sp.freq,
                sp.amp,
                sweep.mean_rpm,
                tr_fmt!(
                    "winkelsynchrones Resampling, {spr} Punkte/Umdrehung",
                    "angle-synchronous resampling, {spr} samples/revolution"
                ),
                max_order.min(sweep.reliable_order),
            );
            tracked = Some(sweep);
            result
        }
    };
    let keep = orders.iter().take_while(|o| **o <= shown_order).count();
    ensure!(
        keep >= 2,
        tr_fmt!(
            "Keine positive Ordnung bis {shown_order} auflösbar: Aufnahmedauer oder nutzbares Frequenzband zu klein",
            "No positive order up to {shown_order} can be resolved: the recording or usable frequency band is too short"
        )
    );
    let orders = orders[..keep].to_vec();
    let amp = amp[..keep].to_vec();
    let mut out = AnalysisOutput::new(
        tr!("Schwingungsanalyse", "Vibration analysis"),
        tr!("Ordnungsanalyse", "Order analysis"),
        sig.label(),
    );
    let mut metrics = vec![
        (tr!("Verfahren", "Method"), Value::Text(method), ""),
        (tr!("Mittlere Drehzahl", "Mean rotational speed"), mean_rpm.into(), "1/min"),
        (
            tr!("Drehfrequenz (1. Ordnung)", "Rotational frequency (1st order)"),
            (mean_rpm / 60.0).into(),
            "Hz",
        ),
        (tr!("Ordnungsauflösung", "Order resolution"), (orders.get(1).copied().unwrap_or(0.0)).into(), ""),
    ];
    if let Some(sweep) = &tracked {
        metrics.extend([
            (tr!("Tacho: minimale Drehzahl", "Tachometer: minimum speed"), sweep.min_rpm.into(), "1/min"),
            (tr!("Tacho: maximale Drehzahl", "Tachometer: maximum speed"), sweep.max_rpm.into(), "1/min"),
            (
                tr!("Anti-Aliasing-Tiefpass", "Anti-aliasing low-pass"),
                sweep
                    .cutoff_hz
                    .map_or_else(|| tr!("nicht nötig", "not needed").into(), |fc| format!("{} Hz", fmt_num(fc)).into()),
                "",
            ),
        ]);
        if sweep.cutoff_hz.is_some() {
            out.summary.push(tr!(
                "Nullphasiger Butterworth-Tiefpass vor der Winkelabtastung. Fester Grenzwert aus der niedrigsten Tachodrehzahl; die angezeigte Ordnung bleibt im Durchlassbereich auch bei der höchsten Drehzahl.",
                "Zero-phase Butterworth before angle resampling. Fixed cutoff from the lowest tachometer speed; the displayed order band remains within the passband at the highest speed."
            ).into());
        }
    }
    if shown_order < max_order {
        out.summary.push(tr_fmt!(
            "Nutzbarer Bereich bis Ordnung {} begrenzt (ursprüngliches Zeitraster und Winkelabtastung).",
            "Usable range limited to order {} (original time grid and angle resampling).",
            fmt_num(shown_order)
        ));
    }
    out.tables.push(Table::key_values(tr!("Ordnungsanalyse", "Order analysis"), metrics));
    let mut t = Table::new(
        tr!("Ordnungen", "Orders"),
        &[tr!("Ordnung", "Order"), tr!("Gefunden bei", "Detected at"), &format!("Amplitude [{u}]")],
    );
    let res = orders.get(1).copied().unwrap_or(1.0);
    let targets = std::iter::once(0.5).chain((1..=shown_order.floor() as usize).map(|k| k as f64));
    for o in targets {
        if o > shown_order {
            break;
        }
        let tol = (0.03 * o).max(2.0 * res);
        if let Some((i, _)) = orders
            .iter()
            .enumerate()
            .filter(|(_, x)| (**x - o).abs() <= tol)
            .max_by(|a, b| amp[a.0].total_cmp(&amp[b.0]))
        {
            t.push(vec![o.into(), orders[i].into(), amp[i].into()]);
        }
    }
    out.tables.push(t);
    let dominant = (1..amp.len()).max_by(|&a, &b| amp[a].total_cmp(&amp[b])).unwrap_or(0);
    out.summary.push(tr_fmt!(
        "Stärkste Ordnung {} mit {} {u}.",
        "Strongest order {} at {} {u}.",
        fmt_num(orders[dominant]),
        fmt_num(amp[dominant])
    ));
    out.plots.push(
        PlotSpec::xy(
            tr_fmt!("Ordnungsspektrum – {}", "Order spectrum – {}", sig.name),
            tr!("Ordnung", "Order"),
            format!("Amplitude [{u}]"),
            vec![Series::line(tr!("Ordnungsspektrum", "Order spectrum"), orders.clone(), amp.clone())],
        )
        .with_vlines((1..=shown_order.floor().min(10.0) as usize).map(|k| (k as f64, format!("{k}."))).collect()),
    );
    out.data.push(DataBlock {
        name: tr!("Ordnungsspektrum", "Order spectrum").into(),
        columns: vec![(tr!("Ordnung", "Order").into(), orders), (format!("Amplitude [{u}]"), amp)],
        chart: true,
        log_y: false,
    });
    if let Some(sweep) = tracked {
        sweep.add_speed_map(&mut out, u, shown_order);
    }
    Ok(out)
}

/// Kennwerte zur Maschinendiagnose: Effektivwert, Scheitelfaktor, Kurtosis,
/// K(t)-Kennwert, dazu Spektrum als Balken der stärksten Linien.
pub fn diagnostics(sig: &Signal) -> AnalysisOutput {
    let x = dsp::detrend_constant(&sig.values);
    let rms = dsp::rms(&x);
    let peak = dsp::max_abs(&x);
    let n = x.len() as f64;
    let m4 = x.iter().map(|v| v.powi(4)).sum::<f64>() / n;
    let kurt = if rms > 0.0 { m4 / rms.powi(4) } else { f64::NAN };
    let crest = if rms > 0.0 { peak / rms } else { f64::NAN };
    let u = sig.unit.as_str();
    let mut out = AnalysisOutput::new(
        tr!("Schwingungsanalyse", "Vibration analysis"),
        tr!("Diagnosekennwerte", "Diagnostic metrics"),
        sig.label(),
    );
    out.tables.push(Table::key_values(
        tr!("Diagnosekennwerte", "Diagnostic metrics"),
        vec![
            (tr!("Effektivwert (ohne Gleichanteil)", "RMS (excluding DC)"), rms.into(), u),
            (tr!("Spitzenwert", "Peak value"), peak.into(), u),
            (tr!("Scheitelfaktor (Crest)", "Crest factor"), crest.into(), ""),
            ("Kurtosis", kurt.into(), ""),
            (tr!("K(t) = Effektivwert · Spitze", "K(t) = RMS · peak"), (rms * peak).into(), &format!("{u}²")),
        ],
    ));
    out.summary.push(if kurt > 4.0 || crest > 6.0 {
        tr_fmt!(
            "Impulsartiger Signalanteil (Kurtosis {}, Crest {}) – Hinweis auf Stoßanregung, z. B. Lagerschaden.",
            "Impulsive component (kurtosis {}, crest factor {}) suggests impact excitation, e.g. bearing damage.",
            fmt_num(kurt),
            fmt_num(crest)
        )
    } else {
        tr_fmt!(
            "Kurtosis {} und Crest {} unauffällig (sinus-/rauschartig).",
            "Kurtosis {} and crest factor {} are unremarkable (sine- or noise-like).",
            fmt_num(kurt),
            fmt_num(crest)
        )
    });
    let sp = frequency::spectrum(&sig.values, sig.fs, Window::Hann, 0);
    let mut idx: Vec<usize> = (1..sp.amp.len().saturating_sub(1))
        .filter(|&i| sp.amp[i] >= sp.amp[i - 1] && sp.amp[i] >= sp.amp[i + 1])
        .collect();
    idx.sort_by(|a, b| sp.amp[*b].total_cmp(&sp.amp[*a]));
    idx.truncate(10);
    let mut t = Table::new(
        tr!("Stärkste Spektrallinien", "Strongest spectral lines"),
        &[tr!("Rang", "Rank"), tr!("Frequenz [Hz]", "Frequency [Hz]"), &format!("Amplitude [{u}]")],
    );
    for (r, i) in idx.iter().enumerate() {
        t.push(vec![(r + 1).into(), sp.freq[*i].into(), sp.amp[*i].into()]);
    }
    out.tables.push(t);
    out.plots.push(PlotSpec::xy(
        tr_fmt!("Stärkste Spektrallinien – {}", "Strongest spectral lines – {}", sig.name),
        tr!("Frequenz [Hz]", "Frequency [Hz]"),
        format!("Amplitude [{u}]"),
        vec![
            Series::line(
                tr!("Linien", "Spectral lines"),
                idx.iter().map(|i| sp.freq[*i]).collect(),
                idx.iter().map(|i| sp.amp[*i]).collect(),
            )
            .with_style(SeriesStyle::Stems),
        ],
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    #[test]
    fn bearing_6205() {
        // SKF 6205: Z = 9, d = 7,94 mm, D = 39,04 mm, α = 0 → BPFO ≈ 3,585·fr, BPFI ≈ 5,415·fr
        let g = BearingGeometry {
            rolling_elements: 9.0,
            ball_diameter: 7.94,
            pitch_diameter: 39.04,
            contact_angle_deg: 0.0,
        };
        let f = g.frequencies(1.0).unwrap();
        assert!((f.bpfo - 3.585).abs() < 0.01, "{}", f.bpfo);
        assert!((f.bpfi - 5.415).abs() < 0.01, "{}", f.bpfi);
    }

    #[test]
    fn bearing_geometry_rejects_nonphysical_parameters() {
        let valid = BearingGeometry {
            rolling_elements: 8.0,
            ball_diameter: 7.0,
            pitch_diameter: 39.0,
            contact_angle_deg: 0.0,
        };
        for invalid in [
            BearingGeometry {
                rolling_elements: 0.0,
                ..valid
            },
            BearingGeometry { ball_diameter: 0.0, ..valid },
            BearingGeometry { pitch_diameter: 7.0, ..valid },
            BearingGeometry {
                contact_angle_deg: 90.0,
                ..valid
            },
        ] {
            assert!(invalid.frequencies(50.0).is_err());
        }
    }

    #[test]
    fn envelope_spectrum_requires_two_frequency_bins_in_band() {
        let sig = Signal {
            name: "Shaker".into(),
            unit: "g".into(),
            values: vec![1.0; 128],
            fs: 1024.0,
            t0: 0.0,
            processing: None,
        };
        assert!(envelope_spectrum(&sig, (100.0, 102.0), None, None).is_err());
    }

    #[test]
    fn constant_speed_order_analysis_rejects_insufficient_samples_or_resolution() {
        let mut sig = Signal {
            name: "a".into(),
            unit: "g".into(),
            values: vec![1.0, 0.0, -1.0],
            fs: 1000.0,
            t0: 0.0,
            processing: None,
        };
        assert!(order_analysis(&sig, SpeedSource::Constant(600.0), 10.0).is_err());
        sig.values.push(0.0);
        assert!(order_analysis(&sig, SpeedSource::Constant(600.0), 10.0).is_err());
        assert!(order_analysis(&sig, SpeedSource::Constant(600.0), 50.0).is_ok());
    }

    #[test]
    fn order_tracking_with_varying_speed() {
        // Drehzahl steigt von 10 auf 20 U/s; Signal = 2. Ordnung, Amplitude 1;
        // Tacho 1 Impuls/U. Ordnungsspektrum muss bei Ordnung 2 ≈ 1 zeigen.
        let fs = 5000.0;
        let n = 20_000;
        let mut phase = 0.0; // in Umdrehungen
        let mut x = Vec::with_capacity(n);
        let mut tacho = Vec::with_capacity(n);
        for i in 0..n {
            let t = i as f64 / fs;
            let fr = 10.0 + 10.0 * t / 4.0;
            phase += fr / fs;
            x.push((2.0 * PI * 2.0 * phase).sin());
            tacho.push(if phase.fract() < 0.1 { 5.0 } else { 0.0 });
        }
        let sig = Signal {
            name: "a".into(),
            unit: "g".into(),
            values: x,
            fs,
            t0: 0.0,
            processing: None,
        };
        let out = order_analysis(
            &sig,
            SpeedSource::Tacho {
                values: &tacho,
                pulses_per_rev: 1.0,
                level: None,
            },
            10.0,
        )
        .unwrap();
        let t = &out.tables[1];
        let row = t.rows.iter().find(|r| r[0] == Value::Num(2.0)).expect("Ordnung 2");
        let Value::Num(a) = row[2] else { panic!() };
        assert!((a - 1.0).abs() < 0.05, "Amplitude 2. Ordnung = {a}");
        let PlotSpec::Heatmap { x, y, z, .. } = &out.plots[1] else {
            panic!("missing speed map")
        };
        assert!(y.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(y.last().unwrap() - y[0] > 400.0);
        let second_order = x.iter().position(|&order| order == 2.0).unwrap();
        let populated: Vec<_> = z.iter().filter(|row| row[second_order].is_finite()).collect();
        assert!(populated.len() > 5);
        assert!(populated.iter().all(|row| (row[second_order] - 1.0).abs() < 0.05));
    }

    #[test]
    fn tachometer_prefilter_suppresses_order_alias_before_angle_sampling() {
        let fs = 4_000.0;
        let period = 400;
        let n = 20 * period;
        let mut tacho = Vec::with_capacity(n);
        let mut signal = Vec::with_capacity(n);
        for i in 0..n {
            let phase = i as f64 / period as f64;
            tacho.push(if i % period < 20 { 5.0 } else { 0.0 });
            // 14× aliases to 2× on a 16-sample/revolution grid. The high
            // tone has ample original time samples, so filtering is required
            // *before* reducing to the angle grid.
            signal.push((2.0 * PI * 2.0 * phase).cos() + 2.0 * (2.0 * PI * 14.0 * phase).cos());
        }
        let sig = Signal {
            name: "vibration".into(),
            unit: "g".into(),
            values: signal,
            fs,
            t0: 0.0,
            processing: None,
        };
        let tracked = TrackedSweep::prepare(&sig, &tacho, 1.0, None, 2.0).unwrap();
        assert_eq!(tracked.samples_per_rev, 16);
        assert_eq!(tracked.cutoff_hz, Some(60.0));
        let filtered = frequency::spectrum(&tracked.samples, 16.0, Window::FlatTop, 0);
        let index = filtered.freq.iter().position(|&order| order == 2.0).unwrap();
        assert!((filtered.amp[index] - 1.0).abs() < 0.02);

        let unfiltered: Vec<_> = (0..tracked.samples.len())
            .map(|index| {
                let i = tracked.time_index(index as f64 / 16.0);
                let a = i.floor() as usize;
                let weight = i - a as f64;
                sig.values[a] * (1.0 - weight) + sig.values[a + 1] * weight
            })
            .collect();
        let unfiltered = frequency::spectrum(&unfiltered, 16.0, Window::FlatTop, 0);
        assert!((unfiltered.amp[index] - 1.0).abs() > 1.0, "alias must be visible without filtering");
    }
}
