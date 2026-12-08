//! Elektrische Größen: Echt-Effektivwert, Netzfrequenz, Oberschwingungen/THD
//! (Fenster über ganze Perioden wie IEC 61000-4-7), Leistung aus Spannung und
//! Strom, Restwelligkeit (Ripple) von Gleichgrößen und Einschaltstrom.

use anyhow::{Result, ensure};
use num_complex::Complex64 as C;

use crate::dsp::{self, fft::rfft, integrate};
use crate::report::{AnalysisOutput, DataBlock, PlotSpec, Series, SeriesStyle, Table, fmt_num};

use super::quantity::{Quantity, classify};
use super::{Signal, events, frequency, time_series_plot};

#[derive(Clone, Debug)]
pub struct HarmonicResult {
    pub f0: f64,
    pub periods: usize,
    pub samples: usize,
    pub dc: f64,
    /// Scheitelwert der h-ten Harmonischen, Index 0 = Ordnung 1
    pub amplitude: Vec<f64>,
    /// Phase in Grad
    pub phase_deg: Vec<f64>,
    /// THD bezogen auf die Grundschwingung (THD-F) in %
    pub thd_percent: f64,
    pub complex: Vec<C>,
}

/// Grundfrequenz: Nulldurchgänge, ersatzweise stärkste Spektrallinie.
pub fn fundamental(x: &[f64], fs: f64) -> f64 {
    let sp = frequency::spectrum(x, fs, crate::dsp::window::Window::Hann, 0);
    match events::frequency_from_crossings(x, fs) {
        // Nulldurchgänge nur nehmen, wenn sie zur Spektrallinie passen (Oberschwingungen
        // können zusätzliche Durchgänge erzeugen)
        Some(f) if (f - sp.dominant_freq).abs() < 0.05 * sp.dominant_freq.max(f) => f,
        _ => sp.dominant_freq,
    }
}

/// Oberschwingungsanalyse über eine ganze Zahl von Perioden (Rechteckfenster ohne Leakage).
pub fn harmonic_analysis(x: &[f64], fs: f64, f0_hint: Option<f64>, max_order: usize) -> Result<HarmonicResult> {
    let f0 = f0_hint.unwrap_or_else(|| fundamental(x, fs));
    ensure!(
        f0.is_finite() && f0 > 0.0,
        tr!("Grundfrequenz nicht bestimmbar", "Fundamental frequency could not be determined")
    );
    let spp = fs / f0; // Abtastwerte je Periode
    ensure!(
        spp >= 4.0,
        tr_fmt!(
            "Abtastrate {} Hz zu klein für {} Hz",
            "Sampling rate of {} Hz is too low for {} Hz",
            fmt_num(fs),
            fmt_num(f0)
        )
    );
    let periods = (x.len() as f64 / spp).floor() as usize;
    ensure!(
        periods >= 1,
        tr!("Weniger als eine Periode im Signal", "The signal contains less than one cycle")
    );
    // Bei vielen Perioden auf höchstens 200 begrenzen (Rechenzeit, Stationarität)
    let periods = periods.min(200);
    let samples = (periods as f64 * spp).round() as usize;
    let samples = samples.min(x.len());
    let seg = &x[..samples];
    let spec = rfft(seg);
    let nf = samples as f64;
    let max_h = max_order.min(((fs / 2.0) / f0).floor() as usize).max(1);
    let mut amplitude = Vec::with_capacity(max_h);
    let mut phase_deg = Vec::with_capacity(max_h);
    let mut complex = Vec::with_capacity(max_h);
    for h in 1..=max_h {
        let k = h * periods;
        if k >= spec.len() {
            break;
        }
        let c = spec[k] * (2.0 / nf);
        amplitude.push(c.norm());
        phase_deg.push(c.arg().to_degrees());
        complex.push(c);
    }
    let a1 = amplitude.first().copied().unwrap_or(0.0);
    let thd = if a1 > 0.0 {
        100.0 * amplitude.iter().skip(1).map(|a| a * a).sum::<f64>().sqrt() / a1
    } else {
        f64::NAN
    };
    Ok(HarmonicResult {
        f0,
        periods,
        samples,
        dc: spec[0].re / nf,
        amplitude,
        phase_deg,
        thd_percent: thd,
        complex,
    })
}

fn si_values(sig: &Signal) -> (Vec<f64>, Quantity, &'static str) {
    let (q, factor, si) = classify(&sig.unit);
    if q == Quantity::Unknown {
        (sig.values.clone(), q, "")
    } else {
        (sig.values.iter().map(|v| v * factor).collect(), q, si)
    }
}

/// Echt-Effektivwert, Netzfrequenz, Kurvenform und Oberschwingungen bis `max_order`.
pub fn ac_analysis(sig: &Signal, max_order: usize) -> Result<AnalysisOutput> {
    let x = &sig.values;
    let u = sig.unit.as_str();
    let hr = harmonic_analysis(x, sig.fs, None, max_order)?;
    let seg = &x[..hr.samples];
    let rms = dsp::rms(seg);
    let dc = dsp::mean(seg);
    let ac = dsp::rms(&dsp::detrend_constant(seg));
    let peak = dsp::max_abs(seg);
    let rect = seg.iter().map(|v| v.abs()).sum::<f64>() / seg.len() as f64;
    let a1 = hr.amplitude.first().copied().unwrap_or(f64::NAN);
    let mut out = AnalysisOutput::new(
        tr!("Elektrische Größen", "Electrical measurements"),
        tr!("Effektivwert und Oberschwingungen", "RMS and harmonics"),
        sig.label(),
    );
    out.tables.push(Table::key_values(
        tr!("Kennwerte", "Metrics"),
        vec![
            (tr!("Grundfrequenz", "Fundamental frequency"), hr.f0.into(), "Hz"),
            (tr!("Ausgewertete Perioden", "Cycles analyzed"), hr.periods.into(), ""),
            (tr!("Echt-Effektivwert (True RMS)", "True RMS"), rms.into(), u),
            (tr!("Gleichanteil", "DC component"), dc.into(), u),
            (tr!("Wechselanteil (RMS)", "AC component (RMS)"), ac.into(), u),
            (tr!("Effektivwert Grundschwingung", "Fundamental RMS"), (a1 / 2f64.sqrt()).into(), u),
            (tr!("Spitzenwert", "Peak value"), peak.into(), u),
            (tr!("Scheitelfaktor", "Crest factor"), (peak / rms).into(), ""),
            (
                tr!("Formfaktor (RMS / Gleichrichtwert)", "Form factor (RMS / rectified mean)"),
                (rms / rect).into(),
                "",
            ),
            (
                tr!("THD (bez. auf Grundschwingung)", "THD (relative to fundamental)"),
                hr.thd_percent.into(),
                "%",
            ),
            (
                tr!("THD-R (bez. auf Gesamt-RMS)", "THD-R (relative to total RMS)"),
                (100.0 * (ac * ac - a1 * a1 / 2.0).max(0.0).sqrt() / ac).into(),
                "%",
            ),
        ],
    ));
    let mut t = Table::new(
        tr!("Oberschwingungen", "Harmonics"),
        &[
            tr!("Ordnung", "Order"),
            tr!("Frequenz [Hz]", "Frequency [Hz]"),
            &tr_fmt!("Scheitelwert [{u}]", "Peak value [{u}]"),
            &tr_fmt!("Effektivwert [{u}]", "RMS [{u}]"),
            tr!("Anteil [%]", "Share [%]"),
            "Phase [°]",
        ],
    );
    for (i, a) in hr.amplitude.iter().enumerate() {
        t.push(vec![
            (i + 1).into(),
            (hr.f0 * (i + 1) as f64).into(),
            (*a).into(),
            (a / 2f64.sqrt()).into(),
            (100.0 * a / a1).into(),
            hr.phase_deg[i].into(),
        ]);
    }
    out.tables.push(t.with_note(tr!(
        "Rechteckfenster über ganze Perioden der Grundfrequenz (vgl. IEC 61000-4-7).",
        "Rectangular window over whole cycles of the fundamental (see IEC 61000-4-7)."
    )));
    out.summary.push(format!(
        "f = {} Hz, U/I_RMS = {} {u}, THD = {} %",
        fmt_num(hr.f0),
        fmt_num(rms),
        fmt_num(hr.thd_percent)
    ));
    if (hr.f0 - 50.0).abs() < 2.0 || (hr.f0 - 60.0).abs() < 2.0 {
        let nominal = if (hr.f0 - 50.0).abs() < 2.0 { 50.0 } else { 60.0 };
        out.summary.push(tr_fmt!(
            "Netzfrequenzabweichung: {} Hz ({} %).",
            "Mains frequency deviation: {} Hz ({}%).",
            fmt_num(hr.f0 - nominal),
            fmt_num(100.0 * (hr.f0 - nominal) / nominal)
        ));
    }
    let orders: Vec<f64> = (1..=hr.amplitude.len()).map(|h| h as f64).collect();
    let pct: Vec<f64> = hr.amplitude.iter().map(|a| 100.0 * a / a1).collect();
    out.plots.push(PlotSpec::xy(
        tr_fmt!("Oberschwingungen – {}", "Harmonics – {}", sig.name),
        tr!("Ordnung", "Order"),
        tr!("Anteil an der Grundschwingung [%]", "Relative to fundamental [%]"),
        vec![Series::line(tr!("Harmonische", "Harmonics"), orders[1..].to_vec(), pct[1..].to_vec()).with_style(SeriesStyle::Bars)],
    ));
    let k = ((3.0 * sig.fs / hr.f0) as usize).min(x.len());
    let short = Signal {
        values: x[..k].to_vec(),
        ..sig.clone()
    };
    out.plots.push(PlotSpec::xy(
        tr_fmt!("Kurvenform (3 Perioden) – {}", "Waveform (3 cycles) – {}", sig.name),
        tr!("Zeit [s]", "Time [s]"),
        sig.y_label(),
        vec![time_series_plot(&short, 4000)],
    ));
    out.data.push(DataBlock {
        name: tr!("Oberschwingungen", "Harmonics").into(),
        columns: vec![
            (tr!("Ordnung", "Order").into(), orders),
            (tr_fmt!("Scheitelwert [{u}]", "Peak value [{u}]"), hr.amplitude.clone()),
            (tr!("Anteil [%]", "Share [%]").into(), pct),
        ],
        chart: true,
        log_y: false,
    });
    Ok(out)
}

#[derive(Clone, Debug)]
pub struct PowerResult {
    pub f0: f64,
    pub u_rms: f64,
    pub i_rms: f64,
    pub p: f64,
    pub s: f64,
    pub q1: f64,
    pub d: f64,
    pub cos_phi1: f64,
    pub phi1_deg: f64,
    pub lambda: f64,
    pub energy_wh: f64,
}

/// Leistung aus Spannung und Strom (gleiches Zeitraster, z. B. über `align_pair`).
pub fn power_values(u: &[f64], i: &[f64], fs: f64) -> Result<PowerResult> {
    let n = u.len().min(i.len());
    ensure!(n >= 8, tr!("Zu wenige Werte", "Too few samples"));
    let (u, i) = (&u[..n], &i[..n]);
    let hu = harmonic_analysis(u, fs, None, 1)?;
    let hi = harmonic_analysis(i, fs, Some(hu.f0), 1)?;
    let m = hu.samples.min(n);
    let (us, is) = (&u[..m], &i[..m]);
    let p = us.iter().zip(is).map(|(a, b)| a * b).sum::<f64>() / m as f64;
    let u_rms = dsp::rms(us);
    let i_rms = dsp::rms(is);
    let s = u_rms * i_rms;
    let (u1, i1) = (hu.complex[0], hi.complex[0]);
    let phi = (u1 * i1.conj()).arg(); // Phasenverschiebung U gegenüber I
    let s1 = u1.norm() * i1.norm() / 2.0;
    let q1 = s1 * phi.sin();
    let d = (s * s - p * p - q1 * q1).max(0.0).sqrt();
    let pt: Vec<f64> = u.iter().zip(i).map(|(a, b)| a * b).collect();
    ensure!(
        pt.iter().all(|value| value.is_finite()),
        tr!("Momentanleistung ist nicht endlich", "Instantaneous power is not finite")
    );
    let e = integrate::cumtrapz(&pt, 1.0 / fs).last().copied().unwrap_or(0.0) / 3600.0;
    Ok(PowerResult {
        f0: hu.f0,
        u_rms,
        i_rms,
        p,
        s,
        q1,
        d,
        cos_phi1: phi.cos(),
        phi1_deg: phi.to_degrees(),
        lambda: if s > 0.0 { p / s } else { f64::NAN },
        energy_wh: e,
    })
}

pub fn power_analysis(u_sig: &Signal, i_sig: &Signal) -> Result<AnalysisOutput> {
    ensure!(
        (u_sig.fs - i_sig.fs).abs() < 1e-6 * u_sig.fs,
        tr!(
            "Spannung und Strom brauchen dieselbe Abtastrate",
            "Voltage and current must have the same sampling rate"
        )
    );
    let (u, qu, _) = si_values(u_sig);
    let (i, qi, _) = si_values(i_sig);
    let r = power_values(&u, &i, u_sig.fs)?;
    let mut out = AnalysisOutput::new(
        tr!("Elektrische Größen", "Electrical measurements"),
        tr!("Leistungsmessung", "Power measurement"),
        format!("{} / {}", u_sig.label(), i_sig.label()),
    );
    if qu != Quantity::Voltage || qi != Quantity::Current {
        out.summary.push(tr_fmt!(
            "Achtung: Einheiten '{}' / '{}' sind nicht als Spannung/Strom erkannt – Werte wurden unverändert multipliziert.",
            "Warning: Units '{}' / '{}' were not recognized as voltage/current; values were multiplied without conversion.",
            u_sig.unit,
            i_sig.unit
        ));
    }
    out.tables.push(Table::key_values(
        tr!("Leistung", "Power"),
        vec![
            (tr!("Frequenz", "Frequency"), r.f0.into(), "Hz"),
            (tr!("Spannung U_RMS", "Voltage U_RMS"), r.u_rms.into(), "V"),
            (tr!("Strom I_RMS", "Current I_RMS"), r.i_rms.into(), "A"),
            (tr!("Wirkleistung P", "Active power P"), r.p.into(), "W"),
            (tr!("Scheinleistung S", "Apparent power S"), r.s.into(), "VA"),
            (tr!("Grundschwingungs-Blindleistung Q₁", "Fundamental reactive power Q₁"), r.q1.into(), "var"),
            (tr!("Verzerrungsleistung D", "Distortion power D"), r.d.into(), "var"),
            (
                tr!("Phasenwinkel φ₁ (U vor I)", "Phase angle φ₁ (voltage leads current)"),
                r.phi1_deg.into(),
                "°",
            ),
            (tr!("Verschiebungsfaktor cos φ₁", "Displacement factor cos φ₁"), r.cos_phi1.into(), ""),
            (tr!("Leistungsfaktor λ = P/S", "Power factor λ = P/S"), r.lambda.into(), ""),
            (tr!("Energie über Messdauer", "Energy over measurement duration"), r.energy_wh.into(), "Wh"),
        ],
    ));
    out.summary.push(format!(
        "P = {} W, S = {} VA, λ = {}, cos φ₁ = {} ({}).",
        fmt_num(r.p),
        fmt_num(r.s),
        fmt_num(r.lambda),
        fmt_num(r.cos_phi1),
        if r.phi1_deg > 0.5 {
            tr!("induktiv", "inductive")
        } else if r.phi1_deg < -0.5 {
            tr!("kapazitiv", "capacitive")
        } else {
            tr!("ohmsch", "resistive")
        }
    ));
    let fs = u_sig.fs;
    let n = u.len().min(i.len());
    let k = ((3.0 * fs / r.f0) as usize).min(n);
    let t: Vec<f64> = (0..k).map(|j| u_sig.t0 + j as f64 / fs).collect();
    let p: Vec<f64> = (0..k).map(|j| u[j] * i[j]).collect();
    out.plots.push(PlotSpec::xy(
        tr_fmt!("Spannung (3 Perioden) – {}", "Voltage (3 cycles) – {}", u_sig.name),
        tr!("Zeit [s]", "Time [s]"),
        "u [V]",
        vec![Series::line("u(t)", t.clone(), u[..k].to_vec())],
    ));
    out.plots.push(PlotSpec::xy(
        tr_fmt!("Strom (3 Perioden) – {}", "Current (3 cycles) – {}", i_sig.name),
        tr!("Zeit [s]", "Time [s]"),
        "i [A]",
        vec![Series::line("i(t)", t.clone(), i[..k].to_vec())],
    ));
    out.plots.push(
        PlotSpec::xy(
            tr!("Augenblicksleistung p(t) = u·i", "Instantaneous power p(t) = u·i"),
            tr!("Zeit [s]", "Time [s]"),
            "p [W]",
            vec![Series::line("p(t)", t, p)],
        )
        .with_hlines(vec![(r.p, "P".into())]),
    );
    Ok(out)
}

/// Restwelligkeit einer Gleichgröße (Netzteil, Batterie, DC-Zwischenkreis).
pub fn ripple(sig: &Signal) -> AnalysisOutput {
    let x = &sig.values;
    let u = sig.unit.as_str();
    let dc = dsp::mean(x);
    let ac = dsp::detrend_constant(x);
    let (lo, hi) = dsp::min_max(x);
    let rms_ac = dsp::rms(&ac);
    let sp = frequency::spectrum(x, sig.fs, crate::dsp::window::Window::Hann, 0);
    let mut out = AnalysisOutput::new(
        tr!("Elektrische Größen", "Electrical measurements"),
        tr!("Restwelligkeit (Ripple)", "Ripple"),
        sig.label(),
    );
    out.tables.push(Table::key_values(
        tr!("Restwelligkeit", "Ripple"),
        vec![
            (tr!("Gleichanteil", "DC component"), dc.into(), u),
            (tr!("Ripple Spitze-Spitze", "Peak-to-peak ripple"), (hi - lo).into(), u),
            (tr!("Ripple Effektivwert", "RMS ripple"), rms_ac.into(), u),
            (
                tr!("Welligkeit (RMS / |DC|)", "Ripple ratio (RMS / |DC|)"),
                (100.0 * rms_ac / dc.abs()).into(),
                "%",
            ),
            (
                tr!("Welligkeit (Spitze-Spitze / |DC|)", "Ripple ratio (peak to peak / |DC|)"),
                (100.0 * (hi - lo) / dc.abs()).into(),
                "%",
            ),
            (tr!("Dominante Ripplefrequenz", "Dominant ripple frequency"), sp.dominant_freq.into(), "Hz"),
            (tr!("Amplitude bei dieser Frequenz", "Amplitude at this frequency"), sp.dominant_amp.into(), u),
        ],
    ));
    out.summary.push(tr_fmt!(
        "DC = {} {u}, Ripple {} {u} Spitze-Spitze ({} %), dominant bei {} Hz.",
        "DC = {} {u}, ripple {} {u} peak to peak ({}%), dominant at {} Hz.",
        fmt_num(dc),
        fmt_num(hi - lo),
        fmt_num(100.0 * (hi - lo) / dc.abs()),
        fmt_num(sp.dominant_freq)
    ));
    out.plots.push(
        PlotSpec::xy(
            tr_fmt!("Signal mit Gleichanteil – {}", "Signal with DC component – {}", sig.name),
            tr!("Zeit [s]", "Time [s]"),
            sig.y_label(),
            vec![time_series_plot(sig, 4000)],
        )
        .with_hlines(vec![(dc, "DC".into())]),
    );
    out
}

/// Einschaltstrom: Spitzenwert, Verhältnis zum stationären Pegel und
/// Abklingzeit (Fenster-Effektivwert bleibt innerhalb ±10 % des Endwerts).
pub fn inrush(sig: &Signal, f0: Option<f64>) -> Result<AnalysisOutput> {
    let x = &sig.values;
    let n = x.len();
    ensure!(
        n >= 8,
        tr!(
            "Signal zu kurz für die Einschaltstrom-Auswertung",
            "Signal is too short for inrush-current analysis"
        )
    );
    let tail = &x[n - (n / 5).max(2)..];
    let i_ss = dsp::rms(tail);
    let i_dc = dsp::mean(tail).abs();
    let is_dc = i_dc > 0.9 * i_ss;
    let mains = (!is_dc).then(|| f0.unwrap_or_else(|| fundamental(tail, sig.fs)));
    let valid_mains = mains.filter(|frequency| (40.0..=70.0).contains(frequency));
    let window_seconds = if is_dc { 0.020 } else { 1.0 / valid_mains.unwrap_or(50.0) };
    let win = ((window_seconds * sig.fs).round() as usize).max(2);
    ensure!(
        win <= n / 4,
        tr!(
            "Signal zu kurz für vier Effektivwert-Fenster der Einschaltstrom-Auswertung",
            "Signal is too short for four RMS windows in inrush-current analysis"
        )
    );
    let blocks: Vec<(f64, f64)> = x
        .chunks(win)
        .filter(|c| c.len() == win)
        .enumerate()
        .map(|(k, c)| (sig.t0 + (k * win + win / 2) as f64 / sig.fs, dsp::rms(c)))
        .collect();
    let (ipk_idx, _) = x
        .iter()
        .enumerate()
        .fold((0usize, 0.0f64), |a, (i, v)| if v.abs() > a.1 { (i, v.abs()) } else { a });
    let ipk = x[ipk_idx];
    let t_pk = sig.t0 + ipk_idx as f64 / sig.fs;
    let first_post_peak_window = ipk_idx.div_ceil(win);
    let settle_window = blocks
        .iter()
        .rposition(|(_, r)| (r - i_ss).abs() > 0.1 * i_ss)
        .map_or(first_post_peak_window, |k| (k + 1).max(first_post_peak_window));
    // Confirm with a complete window and use its start, not its plot midpoint.
    let settle = (settle_window < blocks.len()).then(|| (settle_window * win - ipk_idx) as f64 / sig.fs);
    let u = sig.unit.as_str();
    let mut out = AnalysisOutput::new(
        tr!("Elektrische Größen", "Electrical measurements"),
        tr!("Einschaltstrom", "Inrush current"),
        sig.label(),
    );
    let steady_reference = if is_dc { i_dc } else { 2f64.sqrt() * i_ss };
    let ratio = if steady_reference > 0.0 { ipk.abs() / steady_reference } else { f64::NAN };
    let ratio_label = if is_dc {
        tr!("Verhältnis Spitze / stationärer Mittelwertbetrag", "Inrush peak / absolute steady-state mean")
    } else {
        tr!("Verhältnis Spitze / stationärer Scheitelwert", "Inrush peak / steady-state peak")
    };
    out.tables.push(Table::key_values(
        tr!("Einschaltstrom", "Inrush current"),
        vec![
            (tr!("Spitzenwert", "Peak value"), ipk.into(), u),
            (tr!("Zeitpunkt Spitzenwert", "Time of peak"), t_pk.into(), "s"),
            (tr!("Stationärer Effektivwert (letzte 20 %)", "Steady-state RMS (last 20%)"), i_ss.into(), u),
            (ratio_label, ratio.into(), ""),
            (tr!("Fensterlänge Effektivwert", "RMS window length"), (win as f64 / sig.fs).into(), "s"),
            (
                tr!("Max. Fenster-Effektivwert", "Maximum RMS per window"),
                blocks.iter().map(|b| b.1).fold(0.0, f64::max).into(),
                u,
            ),
            (
                tr!("Abklingzeit bis ±10 % des Endwerts", "Settling time within ±10% of final value"),
                settle.unwrap_or(f64::NAN).into(),
                "s",
            ),
        ],
    ));
    out.summary.push(tr_fmt!(
        "Einschaltspitze {} {u}, Verhältnis zum stationären Bezugswert: {}.",
        "Inrush peak {} {u}, ratio to steady-state reference: {}.",
        fmt_num(ipk),
        fmt_num(ratio)
    ));
    if is_dc {
        out.summary.push(
            tr!(
                "Der stationäre Gleichanteil dominiert. Bezugswert ist der Mittelwertbetrag, Effektivwertfenster: 20 ms.",
                "The steady-state DC component dominates. The reference is the absolute mean; RMS window: 20 ms."
            )
            .into(),
        );
    } else if valid_mains.is_none() {
        out.summary.push(
            tr!(
                "Keine Netzfrequenz zwischen 40 und 70 Hz ermittelt oder vorgegeben; 50 Hz für das Effektivwertfenster verwendet.",
                "No mains frequency between 40 and 70 Hz determined or specified; using 50 Hz for the RMS window."
            )
            .into(),
        );
    }
    out.plots.push(PlotSpec::xy(
        tr_fmt!("Einschaltvorgang – {}", "Switch-on transient – {}", sig.name),
        tr!("Zeit [s]", "Time [s]"),
        sig.y_label(),
        vec![time_series_plot(sig, 4000)],
    ));
    out.plots.push(
        PlotSpec::xy(
            tr_fmt!("Fenster-Effektivwert – {}", "RMS per window – {}", sig.name),
            tr!("Zeit [s]", "Time [s]"),
            tr_fmt!("Effektivwert [{u}]", "RMS [{u}]"),
            vec![Series::line(
                tr!("RMS je Fenster", "RMS per window"),
                blocks.iter().map(|b| b.0).collect(),
                blocks.iter().map(|b| b.1).collect(),
            )],
        )
        .with_hlines(vec![(i_ss, tr!("stationär", "steady state").into())]),
    );
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::report::Value;
    use std::f64::consts::PI;

    #[test]
    fn inrush_rejects_signals_shorter_than_four_two_sample_windows() {
        let mut sig = Signal {
            name: "Strom".into(),
            unit: "A".into(),
            values: Vec::new(),
            fs: 100.0,
            t0: 0.0,
            processing: None,
        };
        for n in 0..8 {
            sig.values.resize(n, 1.0);
            assert!(inrush(&sig, None).is_err());
        }
        sig.values.resize(8, 1.0);
        assert!(inrush(&sig, None).is_ok());
        sig.fs = 1000.0;
        assert!(inrush(&sig, Some(50.0)).is_err());
    }

    #[test]
    fn inrush_dc_step_uses_mean_instead_of_sinusoidal_crest() {
        let mut sig = Signal {
            name: "DC".into(),
            unit: "A".into(),
            values: vec![2.0; 100],
            fs: 1000.0,
            t0: 0.0,
            processing: None,
        };
        sig.values[5] = 10.0;
        let result = inrush(&sig, None).unwrap();
        assert_eq!(result.tables[0].rows[3][1], Value::Num(5.0));
        assert_eq!(result.tables[0].rows[4][1], Value::Num(0.020));
    }

    #[test]
    fn inrush_settling_uses_peak_and_not_window_midpoint_as_origins() {
        let mut sig = Signal {
            name: "Delayed peak".into(),
            unit: "A".into(),
            values: vec![2.0; 120],
            fs: 1000.0,
            t0: 90.0,
            processing: None,
        };
        sig.values[45..55].fill(10.0);
        let result = inrush(&sig, None).unwrap();
        let Value::Num(settling) = result.tables[0].rows[6][1] else {
            panic!("expected numeric settling time")
        };
        assert!((settling - 0.015).abs() < 1e-12);
    }

    #[test]
    fn thd_of_known_signal() {
        // 50 Hz, 325 V Scheitel + 5 % 3. + 3 % 5. Harmonische → THD = √(25+9) = 5,83 %
        let fs = 10_000.0;
        let x: Vec<f64> = (0..10_000)
            .map(|k| {
                let t = k as f64 / fs;
                325.0 * ((2.0 * PI * 50.0 * t).sin() + 0.05 * (2.0 * PI * 150.0 * t).sin() + 0.03 * (2.0 * PI * 250.0 * t).sin())
            })
            .collect();
        let h = harmonic_analysis(&x, fs, None, 50).unwrap();
        assert!((h.f0 - 50.0).abs() < 0.01, "{}", h.f0);
        assert!((h.amplitude[0] - 325.0).abs() < 0.5, "{}", h.amplitude[0]);
        assert!((h.thd_percent - 34f64.sqrt()).abs() < 0.05, "{}", h.thd_percent);
    }

    #[test]
    fn power_with_phase_shift() {
        // 230 V / 10 A RMS, Strom eilt 30° nach → P = 1991,9 W, Q = 1150 var, cos φ = 0,866
        let fs = 10_000.0;
        let (u, i): (Vec<f64>, Vec<f64>) = (0..20_000)
            .map(|k| {
                let w = 2.0 * PI * 50.0 * k as f64 / fs;
                (230.0 * 2f64.sqrt() * w.sin(), 10.0 * 2f64.sqrt() * (w - PI / 6.0).sin())
            })
            .unzip();
        let r = power_values(&u, &i, fs).unwrap();
        assert!((r.p - 1991.86).abs() < 2.0, "{}", r.p);
        assert!((r.q1 - 1150.0).abs() < 2.0, "{}", r.q1);
        assert!((r.cos_phi1 - 0.8660).abs() < 1e-3);
        assert!((r.lambda - 0.8660).abs() < 1e-3);
        assert!(r.d < 5.0);
    }
}
