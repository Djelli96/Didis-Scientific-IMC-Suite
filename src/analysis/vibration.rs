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
    ensure!(f_low > 0.0 && f_low < f_high, "Ungültiges Frequenzband {f_low}–{f_high} Hz");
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
        _ => bail!(
            "Integration braucht einen Beschleunigungs- (g, m/s²) oder Geschwindigkeitskanal (mm/s, m/s). \
             '{}' hat die Einheit '{}'.",
            sig.name,
            sig.unit
        ),
    }
}

pub fn integration_analysis(sig: &Signal, f_low: f64, f_high: f64) -> Result<AnalysisOutput> {
    let k = kinematics(sig, f_low, f_high)?;
    let mut out = AnalysisOutput::new("Schwingungsanalyse", "Beschleunigung, Geschwindigkeit, Weg", sig.label());
    let mut t = Table::new("Kennwerte", &["Größe", "Effektivwert", "Spitze", "Spitze-Spitze", "Einheit"]);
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
        t.push(row("Beschleunigung a", a, "m/s²"));
        t.push(row("Beschleunigung a", &a.iter().map(|v| v / super::quantity::G0).collect::<Vec<_>>(), "g"));
    }
    t.push(row("Schwinggeschwindigkeit v", &k.velocity, "mm/s"));
    t.push(row("Schwingweg s", &k.displacement, "µm"));
    out.tables.push(t.with_note(format!(
        "Integration im Frequenzbereich, Band {}–{} Hz. Eingangseinheit '{}' wurde in SI umgerechnet.",
        fmt_num(f_low),
        fmt_num(f_high.min(0.95 * sig.fs / 2.0)),
        sig.unit
    )));
    out.summary.push(format!(
        "v_RMS = {} mm/s, s_Spitze-Spitze = {} µm",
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
        format!("Schwinggeschwindigkeit – {}", sig.name),
        "Zeit [s]",
        "v [mm/s]",
        vec![time_series_plot(&vs, 4000)],
    ));
    out.plots.push(PlotSpec::xy(
        format!("Schwingweg – {}", sig.name),
        "Zeit [s]",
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
    pub fn frequencies(&self, shaft_hz: f64) -> BearingFrequencies {
        let r = self.ball_diameter / self.pitch_diameter * self.contact_angle_deg.to_radians().cos();
        let z = self.rolling_elements;
        BearingFrequencies {
            ftf: shaft_hz / 2.0 * (1.0 - r),
            bpfo: z * shaft_hz / 2.0 * (1.0 - r),
            bpfi: z * shaft_hz / 2.0 * (1.0 + r),
            bsf: self.pitch_diameter / (2.0 * self.ball_diameter) * shaft_hz * (1.0 - r * r),
        }
    }
}

/// Hüllkurvenspektrum (Envelope): Bandpass um die angeregte Resonanz → Hilbert-Hüllkurve
/// → Spektrum. Lagerschäden erscheinen als Linien bei BPFO/BPFI/BSF und Vielfachen.
pub fn envelope_spectrum(sig: &Signal, band: (f64, f64), shaft_hz: Option<f64>, bearing: Option<BearingGeometry>) -> Result<AnalysisOutput> {
    let (f1, f2) = band;
    ensure!(
        f1 > 0.0 && f2 > f1 && f2 < sig.fs / 2.0,
        "Bandpass {f1}–{f2} Hz muss unterhalb Nyquist ({} Hz) liegen",
        sig.fs / 2.0
    );
    let xf = filter::bandpass(&sig.values, sig.fs, f1, f2, 4)?;
    let env = dsp::detrend_constant(&hilbert::envelope(&xf));
    let sp = frequency::spectrum(&env, sig.fs, Window::Hann, 0);
    // nur bis zur oberen Bandgrenze sinnvoll (Hüllkurve ist schmalbandig)
    let fmax = (f2 - f1).min(sig.fs / 2.0);
    let keep = sp.freq.iter().take_while(|f| **f <= fmax).count().max(2);
    let freq = sp.freq[..keep].to_vec();
    let amp = sp.amp[..keep].to_vec();
    let u = sig.unit.as_str();

    let mut out = AnalysisOutput::new("Schwingungsanalyse", "Hüllkurvenspektrum (Wälzlagerdiagnose)", sig.label());
    let mut vlines = Vec::new();
    let mut kv = vec![
        ("Bandpass", Value::Text(format!("{}–{} Hz", fmt_num(f1), fmt_num(f2))), ""),
        ("Frequenzauflösung", sp.df.into(), "Hz"),
        ("Dominante Hüllkurvenfrequenz", sp.dominant_freq.into(), "Hz"),
        ("Amplitude", sp.dominant_amp.into(), u),
    ];
    if let Some(fr) = shaft_hz {
        kv.push(("Drehfrequenz", fr.into(), "Hz"));
    }
    out.tables.push(Table::key_values("Hüllkurve", kv));

    if let (Some(fr), Some(geo)) = (shaft_hz, bearing) {
        let bf = geo.frequencies(fr);
        // Untergrund: Median des Hüllkurvenspektrums
        let mut sorted = amp.clone();
        sorted.sort_by(|a, b| a.total_cmp(b));
        let floor = sorted[sorted.len() / 2].max(1e-300);
        let mut t = Table::new(
            "Lager-Schadfrequenzen",
            &[
                "Komponente",
                "Ordnung",
                "Erwartet [Hz]",
                "Gefunden [Hz]",
                &format!("Amplitude [{u}]"),
                "Abstand zum Untergrund [dB]",
            ],
        );
        let comps = [
            ("Käfig (FTF)", bf.ftf),
            ("Außenring (BPFO)", bf.bpfo),
            ("Innenring (BPFI)", bf.bpfi),
            ("Wälzkörper (2·BSF)", 2.0 * bf.bsf),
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
                        hits.push(format!("{name} ({} dB über Untergrund)", fmt_num(db)));
                    }
                }
            }
            vlines.push((f, name.split(' ').next().unwrap_or(name).to_string()));
        }
        out.tables.push(t.with_note(format!(
            "Lagergeometrie: Z = {}, d = {}, D = {}, α = {}°. Toleranz ±2 %.",
            fmt_num(geo.rolling_elements),
            fmt_num(geo.ball_diameter),
            fmt_num(geo.pitch_diameter),
            fmt_num(geo.contact_angle_deg)
        )));
        out.summary.push(if hits.is_empty() {
            "Keine Lager-Schadfrequenz ragt deutlich (> 10 dB) aus dem Untergrund.".into()
        } else {
            format!("Auffällig: {}.", hits.join(", "))
        });
    } else if let Some(fr) = shaft_hz {
        for h in 1..=5 {
            vlines.push((fr * h as f64, format!("{h}×")));
        }
    }
    out.plots.push(
        PlotSpec::xy(
            format!("Hüllkurvenspektrum – {}", sig.name),
            "Frequenz [Hz]",
            format!("Amplitude [{u}]"),
            vec![Series::line("Hüllkurvenspektrum", freq.clone(), amp.clone())],
        )
        .with_vlines(vlines),
    );
    out.data.push(DataBlock {
        name: "Hüllkurvenspektrum".into(),
        columns: vec![("Frequenz [Hz]".into(), freq), (format!("Amplitude [{u}]"), amp)],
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

/// Ordnungsspektrum. Bei Tacho: winkelsynchrones Resampling (Order Tracking), damit
/// Ordnungslinien auch bei schwankender Drehzahl scharf bleiben.
pub fn order_analysis(sig: &Signal, speed: SpeedSource, max_order: f64) -> Result<AnalysisOutput> {
    ensure!(sig.values.len() >= 4, "Zu wenige Werte für eine Ordnungsanalyse");
    ensure!(max_order.is_finite() && max_order > 0.0, "Maximale Ordnung muss endlich und > 0 sein");
    let u = sig.unit.as_str();
    let (orders, amp, mean_rpm, method) = match speed {
        SpeedSource::Constant(rpm) => {
            ensure!(rpm.is_finite() && rpm > 0.0, "Drehzahl muss endlich und > 0 sein");
            let fr = rpm / 60.0;
            let sp = frequency::spectrum(&sig.values, sig.fs, Window::FlatTop, 0);
            let o: Vec<f64> = sp.freq.iter().map(|f| f / fr).collect();
            (o, sp.amp, rpm, "konstante Drehzahl (Frequenz / Drehfrequenz)".to_string())
        }
        SpeedSource::Tacho { values, pulses_per_rev, level } => {
            ensure!(
                pulses_per_rev.is_finite() && pulses_per_rev > 0.0,
                "Impulse pro Umdrehung müssen endlich und > 0 sein"
            );
            let n = values.len().min(sig.values.len());
            let (lo, hi) = dsp::min_max(&values[..n]);
            ensure!(hi > lo, "Tachokanal ist konstant");
            let lvl = level.unwrap_or((lo + hi) / 2.0);
            let edges = events::rising_edges(&values[..n], lvl, 0.1 * (hi - lo));
            ensure!(edges.len() >= 4, "Zu wenige Tachoimpulse ({}) – Schwelle prüfen", edges.len());
            // Winkel (in Umdrehungen) an den Impulsen
            let rev: Vec<f64> = (0..edges.len()).map(|k| k as f64 / pulses_per_rev).collect();
            let spr = (4.0 * max_order).ceil().max(16.0) as usize; // Abtastpunkte je Umdrehung
            let total_rev = rev[rev.len() - 1];
            let m = (total_rev * spr as f64).floor() as usize;
            ensure!(m >= 2 * spr, "Zu wenige Umdrehungen für eine Ordnungsanalyse");
            let mut resampled = Vec::with_capacity(m);
            for j in 0..m {
                let r = j as f64 / spr as f64;
                let idx = dsp::interp(r, &rev, &edges); // gebrochener Abtastindex
                let i0 = idx.floor() as usize;
                let w = idx - i0 as f64;
                let v = if i0 + 1 < n {
                    sig.values[i0] * (1.0 - w) + sig.values[i0 + 1] * w
                } else {
                    sig.values[n - 1]
                };
                resampled.push(v);
            }
            let sp = frequency::spectrum(&resampled, spr as f64, Window::FlatTop, 0);
            let dur = (edges[edges.len() - 1] - edges[0]) / sig.fs;
            (
                sp.freq,
                sp.amp,
                60.0 * total_rev / dur,
                format!("winkelsynchrones Resampling, {spr} Punkte/Umdrehung"),
            )
        }
    };
    let keep = orders.iter().take_while(|o| **o <= max_order).count();
    ensure!(
        keep >= 2,
        "Keine positive Ordnung bis {max_order} auflösbar: Messsignal zu kurz oder maximale Ordnung zu klein"
    );
    let orders = orders[..keep].to_vec();
    let amp = amp[..keep].to_vec();
    let mut out = AnalysisOutput::new("Schwingungsanalyse", "Ordnungsanalyse", sig.label());
    out.tables.push(Table::key_values(
        "Ordnungsanalyse",
        vec![
            ("Verfahren", Value::Text(method), ""),
            ("Mittlere Drehzahl", mean_rpm.into(), "1/min"),
            ("Drehfrequenz (1. Ordnung)", (mean_rpm / 60.0).into(), "Hz"),
            ("Ordnungsauflösung", (orders.get(1).copied().unwrap_or(0.0)).into(), ""),
        ],
    ));
    let mut t = Table::new("Ordnungen", &["Ordnung", "Gefunden bei", &format!("Amplitude [{u}]")]);
    let res = orders.get(1).copied().unwrap_or(1.0);
    let mut targets: Vec<f64> = vec![0.5];
    targets.extend((1..=max_order.floor() as usize).map(|k| k as f64));
    for o in targets {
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
    out.summary
        .push(format!("Stärkste Ordnung {} mit {} {u}.", fmt_num(orders[dominant]), fmt_num(amp[dominant])));
    out.plots.push(
        PlotSpec::xy(
            format!("Ordnungsspektrum – {}", sig.name),
            "Ordnung",
            format!("Amplitude [{u}]"),
            vec![Series::line("Ordnungsspektrum", orders.clone(), amp.clone())],
        )
        .with_vlines((1..=max_order.floor().min(10.0) as usize).map(|k| (k as f64, format!("{k}."))).collect()),
    );
    out.data.push(DataBlock {
        name: "Ordnungsspektrum".into(),
        columns: vec![("Ordnung".into(), orders), (format!("Amplitude [{u}]"), amp)],
        chart: true,
        log_y: false,
    });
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
    let mut out = AnalysisOutput::new("Schwingungsanalyse", "Diagnosekennwerte", sig.label());
    out.tables.push(Table::key_values(
        "Diagnosekennwerte",
        vec![
            ("Effektivwert (ohne Gleichanteil)", rms.into(), u),
            ("Spitzenwert", peak.into(), u),
            ("Scheitelfaktor (Crest)", crest.into(), ""),
            ("Kurtosis", kurt.into(), ""),
            ("K(t) = Effektivwert · Spitze", (rms * peak).into(), &format!("{u}²")),
        ],
    ));
    out.summary.push(if kurt > 4.0 || crest > 6.0 {
        format!(
            "Impulsartiger Signalanteil (Kurtosis {}, Crest {}) – Hinweis auf Stoßanregung, z. B. Lagerschaden.",
            fmt_num(kurt),
            fmt_num(crest)
        )
    } else {
        format!("Kurtosis {} und Crest {} unauffällig (sinus-/rauschartig).", fmt_num(kurt), fmt_num(crest))
    });
    let sp = frequency::spectrum(&sig.values, sig.fs, Window::Hann, 0);
    let mut idx: Vec<usize> = (1..sp.amp.len().saturating_sub(1))
        .filter(|&i| sp.amp[i] >= sp.amp[i - 1] && sp.amp[i] >= sp.amp[i + 1])
        .collect();
    idx.sort_by(|a, b| sp.amp[*b].total_cmp(&sp.amp[*a]));
    idx.truncate(10);
    let mut t = Table::new("Stärkste Spektrallinien", &["Rang", "Frequenz [Hz]", &format!("Amplitude [{u}]")]);
    for (r, i) in idx.iter().enumerate() {
        t.push(vec![(r + 1).into(), sp.freq[*i].into(), sp.amp[*i].into()]);
    }
    out.tables.push(t);
    out.plots.push(PlotSpec::xy(
        format!("Stärkste Spektrallinien – {}", sig.name),
        "Frequenz [Hz]",
        format!("Amplitude [{u}]"),
        vec![Series::line("Linien", idx.iter().map(|i| sp.freq[*i]).collect(), idx.iter().map(|i| sp.amp[*i]).collect()).with_style(SeriesStyle::Stems)],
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
        let f = g.frequencies(1.0);
        assert!((f.bpfo - 3.585).abs() < 0.01, "{}", f.bpfo);
        assert!((f.bpfi - 5.415).abs() < 0.01, "{}", f.bpfi);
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
    }
}
