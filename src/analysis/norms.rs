//! Normbewertungen.
//!
//! * ISO 10816 / ISO 20816: Effektivwert der **Schwinggeschwindigkeit** (mm/s) im Band
//!   10–1000 Hz. Die alte Version nahm den RMS des Rohsignals – bei Beschleunigungs-
//!   sensoren ist das physikalisch falsch. Hier wird Beschleunigung korrekt
//!   integriert; die Einheit des Kanals bestimmt die Umrechnung.
//! * ISO 2631-1: frequenzbewertete Beschleunigung mit den Bewertungsfiltern Wk/Wd/Wc
//!   (statt eines einfachen Bandpasses), dazu VDV, MTVV und Tages-Exposition A(8).
//! * DIN EN 60068-2-6/-64: Spitzen- und Effektivwert der Beschleunigung gegen Grenzwert.

use std::f64::consts::PI;

use anyhow::{Result, bail};
use num_complex::Complex64 as C;

use crate::dsp::{
    self,
    fft::{irfft, rfft, rfftfreq},
    integrate,
};
use crate::report::{AnalysisOutput, PlotSpec, Series, Table, Value, fmt_num};

use super::quantity::{G0, Quantity, classify};
use super::{Signal, time_series_plot};

/// Maschinenklassen mit Zonengrenzen A/B, B/C, C/D in mm/s (RMS).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MachineClass {
    Iso10816_1ClassI,
    Iso10816_1ClassII,
    Iso10816_1ClassIII,
    Iso10816_1ClassIV,
    Iso10816_3Group1Rigid,
    Iso10816_3Group1Flexible,
    Iso10816_3Group2Rigid,
    Iso10816_3Group2Flexible,
}

impl MachineClass {
    pub const ALL: [MachineClass; 8] = [
        MachineClass::Iso10816_1ClassI,
        MachineClass::Iso10816_1ClassII,
        MachineClass::Iso10816_1ClassIII,
        MachineClass::Iso10816_1ClassIV,
        MachineClass::Iso10816_3Group1Rigid,
        MachineClass::Iso10816_3Group1Flexible,
        MachineClass::Iso10816_3Group2Rigid,
        MachineClass::Iso10816_3Group2Flexible,
    ];

    pub fn name(self) -> &'static str {
        match self {
            MachineClass::Iso10816_1ClassI => "ISO 10816-1 Klasse I (kleine Maschinen ≤ 15 kW)",
            MachineClass::Iso10816_1ClassII => "ISO 10816-1 Klasse II (mittlere Maschinen 15–75 kW)",
            MachineClass::Iso10816_1ClassIII => "ISO 10816-1 Klasse III (große Maschinen, starr)",
            MachineClass::Iso10816_1ClassIV => "ISO 10816-1 Klasse IV (große Maschinen, elastisch)",
            MachineClass::Iso10816_3Group1Rigid => "ISO 10816-3 Gruppe 1 (300 kW–50 MW), starr",
            MachineClass::Iso10816_3Group1Flexible => "ISO 10816-3 Gruppe 1 (300 kW–50 MW), elastisch",
            MachineClass::Iso10816_3Group2Rigid => "ISO 10816-3 Gruppe 2 (15–300 kW), starr",
            MachineClass::Iso10816_3Group2Flexible => "ISO 10816-3 Gruppe 2 (15–300 kW), elastisch",
        }
    }

    pub fn limits(self) -> [f64; 3] {
        match self {
            MachineClass::Iso10816_1ClassI => [0.71, 1.8, 4.5],
            MachineClass::Iso10816_1ClassII => [1.12, 2.8, 7.1],
            MachineClass::Iso10816_1ClassIII => [1.8, 4.5, 11.2],
            MachineClass::Iso10816_1ClassIV => [2.8, 7.1, 18.0],
            MachineClass::Iso10816_3Group1Rigid => [2.3, 4.5, 7.1],
            MachineClass::Iso10816_3Group1Flexible => [3.5, 7.1, 11.0],
            MachineClass::Iso10816_3Group2Rigid => [1.4, 2.8, 4.5],
            MachineClass::Iso10816_3Group2Flexible => [2.3, 4.5, 7.1],
        }
    }
}

fn zone(v: f64, l: [f64; 3]) -> (&'static str, &'static str) {
    if v < l[0] {
        ("A", "Neu in Betrieb genommene Maschinen")
    } else if v < l[1] {
        ("B", "Uneingeschränkter Langzeitbetrieb zulässig")
    } else if v < l[2] {
        ("C", "Kein Dauerbetrieb – Abhilfe bei Gelegenheit")
    } else {
        ("D", "Schwingungen können Schäden verursachen")
    }
}

/// Schwinggeschwindigkeit in mm/s im Band [f1, f2] aus Beschleunigung oder Geschwindigkeit.
pub fn velocity_mm_s(sig: &Signal, f1: f64, f2: f64) -> Result<Vec<f64>> {
    let (q, factor, _) = classify(&sig.unit);
    let f2 = f2.min(sig.fs / 2.0 * 0.95);
    match q {
        Quantity::Acceleration => {
            let a_si: Vec<f64> = sig.values.iter().map(|v| v * factor).collect();
            Ok(integrate::integrate_frequency_domain(&a_si, sig.fs, f1, f2)
                .iter()
                .map(|v| v * 1000.0)
                .collect())
        }
        Quantity::Velocity => {
            let v_si: Vec<f64> = sig.values.iter().map(|v| v * factor * 1000.0).collect();
            Ok(band_limit(&v_si, sig.fs, f1, f2))
        }
        _ => bail!(
            "ISO 10816/20816 braucht Beschleunigung (g, m/s²) oder Geschwindigkeit (mm/s, m/s). \
             Kanal '{}' hat die Einheit '{}'. Bitte Einheit prüfen.",
            sig.name,
            sig.unit
        ),
    }
}

/// Idealer Bandpass im Frequenzbereich (für RMS-Kennwerte).
pub fn band_limit(x: &[f64], fs: f64, f1: f64, f2: f64) -> Vec<f64> {
    let n = x.len();
    let spec = rfft(&dsp::detrend_constant(x));
    let freq = rfftfreq(n, fs);
    let out: Vec<C> = spec
        .iter()
        .zip(&freq)
        .map(|(v, f)| if *f >= f1 && *f <= f2 { *v } else { C::new(0.0, 0.0) })
        .collect();
    irfft(&out, n)
}

pub fn iso_10816(sig: &Signal, class: MachineClass, f_low: f64) -> Result<AnalysisOutput> {
    let v = velocity_mm_s(sig, f_low, 1000.0)?;
    let steady = integrate::steady_slice(&v);
    let rms = dsp::rms(steady);
    let peak = dsp::max_abs(steady);
    let l = class.limits();
    let (z, meaning) = zone(rms, l);
    let mut out = AnalysisOutput::new("Normbewertung", "Schwingstärke nach ISO 10816 / ISO 20816", sig.label());
    out.tables.push(Table::key_values(
        "Bewertung",
        vec![
            ("Maschinenklasse", Value::Text(class.name().into()), ""),
            (
                "Frequenzband",
                Value::Text(format!("{}–{} Hz", fmt_num(f_low), fmt_num(1000f64.min(sig.fs / 2.0 * 0.95)))),
                "",
            ),
            ("Schwinggeschwindigkeit v_RMS", rms.into(), "mm/s"),
            ("Schwinggeschwindigkeit v_Spitze", peak.into(), "mm/s"),
            (
                "Zonengrenzen A/B – B/C – C/D",
                Value::Text(format!("{} – {} – {}", fmt_num(l[0]), fmt_num(l[1]), fmt_num(l[2]))),
                "mm/s",
            ),
            ("Zone", z.into(), ""),
            ("Bedeutung", meaning.into(), ""),
        ],
    ));
    out.summary.push(format!("v_RMS = {} mm/s → Zone {z}: {meaning}.", fmt_num(rms)));
    if classify(&sig.unit).0 == Quantity::Acceleration {
        out.summary.push(format!(
            "Geschwindigkeit durch Integration der Beschleunigung ({}) im Frequenzbereich berechnet.",
            sig.unit
        ));
    }
    let vs = Signal {
        name: format!("{} (v)", sig.name),
        unit: "mm/s".into(),
        values: v,
        ..sig.clone()
    };
    out.plots.push(
        PlotSpec::xy(
            format!("Schwinggeschwindigkeit – {}", sig.name),
            "Zeit [s]",
            "v [mm/s]",
            vec![time_series_plot(&vs, 4000)],
        )
        .with_hlines(vec![(l[1], "B/C".into()), (-l[1], String::new()), (l[2], "C/D".into()), (-l[2], String::new())]),
    );
    Ok(out)
}

/// Bewertungsfilter nach ISO 2631-1 / ISO 8041.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weighting {
    /// vertikal (z), sitzend/stehend – Gesundheit, Komfort
    Wk,
    /// horizontal (x, y)
    Wd,
    /// Rückenlehne x
    Wc,
}

impl Weighting {
    pub const ALL: [Weighting; 3] = [Weighting::Wk, Weighting::Wd, Weighting::Wc];
    pub fn name(self) -> &'static str {
        match self {
            Weighting::Wk => "Wk (vertikal, z)",
            Weighting::Wd => "Wd (horizontal, x/y)",
            Weighting::Wc => "Wc (Rückenlehne)",
        }
    }

    /// Frequenzgang H(j2πf)
    pub fn response(self, f: f64) -> C {
        let s = C::new(0.0, 2.0 * PI * f);
        let w = |f: f64| 2.0 * PI * f;
        let q1 = 1.0 / 2f64.sqrt();
        let (f1, f2) = (0.4, 100.0);
        let (f3, f4, q4, step) = match self {
            Weighting::Wk => (12.5, 12.5, 0.63, Some((2.37, 0.91, 3.35, 0.91))),
            Weighting::Wd => (2.0, 2.0, 0.63, None),
            Weighting::Wc => (8.0, 8.0, 0.63, None),
        };
        let (w1, w2, w3, w4) = (w(f1), w(f2), w(f3), w(f4));
        let hh = s * s / (s * s + s * w1 / q1 + w1 * w1);
        let hl = w2 * w2 / (s * s + s * w2 / q1 + w2 * w2);
        let ht = (1.0 + s / w3) / (1.0 + s / (q4 * w4) + s * s / (w4 * w4));
        let hs = match step {
            Some((f5, q5, f6, q6)) => {
                let (w5, w6) = (w(f5), w(f6));
                (1.0 + s / (q5 * w5) + s * s / (w5 * w5)) / (1.0 + s / (q6 * w6) + s * s / (w6 * w6)) * (w5 / w6).powi(2)
            }
            None => C::new(1.0, 0.0),
        };
        hh * hl * ht * hs
    }
}

pub fn iso_2631(sig: &Signal, weighting: Weighting, exposure_hours: f64) -> Result<AnalysisOutput> {
    let (q, factor, _) = classify(&sig.unit);
    if q != Quantity::Acceleration {
        bail!("ISO 2631 braucht eine Beschleunigung (g oder m/s²); Kanal '{}' hat '{}'", sig.name, sig.unit);
    }
    let a: Vec<f64> = sig.values.iter().map(|v| v * factor).collect();
    let n = a.len();
    let spec = rfft(&dsp::detrend_constant(&a));
    let freq = rfftfreq(n, sig.fs);
    let weighted: Vec<C> = spec.iter().zip(&freq).map(|(v, f)| v * weighting.response(*f)).collect();
    let aw = irfft(&weighted, n);
    let rms = dsp::rms(&aw);
    let dt = 1.0 / sig.fs;
    let vdv = (aw.iter().map(|v| v.powi(4)).sum::<f64>() * dt).powf(0.25);
    // MTVV: maximaler gleitender Effektivwert über 1 s
    let win = (sig.fs as usize).max(1).min(n);
    let mut acc: f64 = aw[..win].iter().map(|v| v * v).sum();
    let mut mtvv = acc;
    for i in win..n {
        acc += aw[i] * aw[i] - aw[i - win] * aw[i - win];
        mtvv = mtvv.max(acc);
    }
    let mtvv = (mtvv / win as f64).max(0.0).sqrt();
    let crest = dsp::max_abs(&aw) / rms;
    let a8 = rms * (exposure_hours / 8.0).sqrt();
    let comfort = if rms < 0.315 {
        "nicht unangenehm"
    } else if rms < 0.63 {
        "etwas unangenehm"
    } else if rms < 1.0 {
        "ziemlich unangenehm"
    } else if rms < 1.6 {
        "unangenehm"
    } else if rms < 2.5 {
        "sehr unangenehm"
    } else {
        "extrem unangenehm"
    };
    let mut out = AnalysisOutput::new("Normbewertung", "Ganzkörperschwingungen nach ISO 2631-1", sig.label());
    out.tables.push(Table::key_values(
        "Kennwerte",
        vec![
            ("Bewertungsfilter", Value::Text(weighting.name().into()), ""),
            ("Frequenzbewertete Beschleunigung a_w", rms.into(), "m/s²"),
            ("Scheitelfaktor", crest.into(), ""),
            ("Vibration Dose Value VDV", vdv.into(), "m/s^1,75"),
            ("MTVV (1 s)", mtvv.into(), "m/s²"),
            ("Komfort (Anhang C)", comfort.into(), ""),
            ("Expositionsdauer je Tag", exposure_hours.into(), "h"),
            ("Tages-Exposition A(8)", a8.into(), "m/s²"),
            ("Auslösewert / Grenzwert (2002/44/EG)", Value::Text("0,5 / 1,15".into()), "m/s²"),
        ],
    ));
    if crest > 9.0 {
        out.summary.push(format!(
            "Scheitelfaktor {} > 9: Nach ISO 2631-1 ist zusätzlich der VDV maßgeblich.",
            fmt_num(crest)
        ));
    }
    out.summary.push(format!(
        "a_w = {} m/s² ({comfort}); A(8) = {} m/s² – {}",
        fmt_num(rms),
        fmt_num(a8),
        if a8 >= 1.15 {
            "Expositionsgrenzwert überschritten!"
        } else if a8 >= 0.5 {
            "Auslösewert überschritten."
        } else {
            "unter dem Auslösewert."
        }
    ));
    let fplot: Vec<f64> = (0..200).map(|i| 0.1 * 10f64.powf(i as f64 * 3.5 / 199.0)).collect();
    let mag: Vec<f64> = fplot.iter().map(|f| weighting.response(*f).norm()).collect();
    out.plots.push(
        PlotSpec::xy(
            format!("Bewertungsfilter {}", weighting.name()),
            "Frequenz [Hz]",
            "|H|",
            vec![Series::line("|H(f)|", fplot, mag)],
        )
        .log_x(),
    );
    let ws = Signal {
        name: format!("{} (a_w)", sig.name),
        unit: "m/s²".into(),
        values: aw,
        ..sig.clone()
    };
    out.plots.push(PlotSpec::xy(
        format!("Bewertete Beschleunigung – {}", sig.name),
        "Zeit [s]",
        "a_w [m/s²]",
        vec![time_series_plot(&ws, 4000)],
    ));
    Ok(out)
}

pub fn din_en_60068(sig: &Signal, limit_g: Option<f64>) -> AnalysisOutput {
    let (q, factor, _) = classify(&sig.unit);
    let to_g = if q == Quantity::Acceleration { factor / G0 } else { 1.0 };
    let peak = dsp::max_abs(&sig.values) * to_g;
    let rms = dsp::rms(&dsp::detrend_constant(&sig.values)) * to_g;
    let mut out = AnalysisOutput::new("Normbewertung", "Prüfung nach DIN EN 60068-2-6 / -64", sig.label());
    let mut rows = vec![("Spitzenbeschleunigung", Value::Num(peak), "g"), ("Effektivwert (g_RMS)", Value::Num(rms), "g")];
    if let Some(l) = limit_g {
        rows.push(("Grenzwert (Spitze)", Value::Num(l), "g"));
        rows.push(("Bestanden", Value::Bool(peak <= l), ""));
        out.summary.push(if peak <= l {
            format!("Bestanden: Spitze {} g ≤ {} g.", fmt_num(peak), fmt_num(l))
        } else {
            format!("NICHT bestanden: Spitze {} g > {} g.", fmt_num(peak), fmt_num(l))
        });
    }
    if q != Quantity::Acceleration {
        out.summary.push(format!(
            "Hinweis: Einheit '{}' ist keine Beschleunigung – Werte unverändert als g interpretiert.",
            sig.unit
        ));
    }
    out.tables.push(Table::key_values("Kennwerte", rows));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wk_reference_values() {
        // ISO 2631-1 Tabelle 3: Wk bei 1 Hz ≈ 0,482; bei 8 Hz ≈ 1,024; Wd bei 1 Hz ≈ 1,011
        assert!(
            (Weighting::Wk.response(1.0).norm() - 0.482).abs() < 0.02,
            "{}",
            Weighting::Wk.response(1.0).norm()
        );
        assert!(
            (Weighting::Wk.response(8.0).norm() - 1.024).abs() < 0.03,
            "{}",
            Weighting::Wk.response(8.0).norm()
        );
        assert!(
            (Weighting::Wd.response(1.0).norm() - 1.011).abs() < 0.03,
            "{}",
            Weighting::Wd.response(1.0).norm()
        );
    }

    #[test]
    fn velocity_from_acceleration_in_g() {
        // a = 1 g Spitze bei 100 Hz → v_peak = 9.80665/(2π·100) m/s = 15.6 mm/s, RMS 11.04 mm/s
        let fs = 10_000.0;
        let a: Vec<f64> = (0..20_000).map(|i| (2.0 * PI * 100.0 * i as f64 / fs).sin()).collect();
        let sig = Signal {
            name: "a".into(),
            unit: "g".into(),
            values: a,
            fs,
            t0: 0.0,
            processing: None,
        };
        let v = velocity_mm_s(&sig, 10.0, 1000.0).unwrap();
        let rms = dsp::rms(&v[2000..18000]);
        assert!((rms - 11.036).abs() < 0.1, "rms = {rms}");
    }
}
