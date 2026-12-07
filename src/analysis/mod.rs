//! Fachliche Auswertungen. Jede Funktion liefert ein
//! [`AnalysisOutput`](crate::report::AnalysisOutput) mit Tabellen und Diagrammen.

pub mod anomaly;
pub mod calculator;
pub mod correlation;
pub mod electrical;
pub mod events;
pub mod fatigue;
pub mod frequency;
pub mod norms;
pub mod quality;
pub mod quantity;
pub mod statistics;
pub mod timedomain;
pub mod timefreq;
pub mod uncertainty;
pub mod vibration;

use crate::data::Channel;

/// Ein auszuwertendes Signal (äquidistant, physikalische Werte).
#[derive(Clone, Debug)]
pub struct Signal {
    pub name: String,
    pub unit: String,
    pub values: Vec<f64>,
    /// Abtastrate in Hz
    pub fs: f64,
    /// Startzeit in s
    pub t0: f64,
    /// z. B. „gefiltert: Butterworth Tiefpass 50 Hz“
    pub processing: Option<String>,
}

impl Signal {
    pub fn from_channel(ch: &Channel, fs_override: Option<f64>) -> anyhow::Result<Self> {
        let fs = fs_override.or(ch.sample_rate()).ok_or_else(|| {
            anyhow::anyhow!(tr_fmt!(
                "Kanal '{}': Abtastrate unbekannt – bitte in der Kopfzeile manuell setzen",
                "Channel '{}': sampling rate unknown – please set it manually in the header",
                ch.name
            ))
        })?;
        anyhow::ensure!(fs.is_finite() && fs > 0.0, tr_fmt!("Ungültige Abtastrate {fs}", "Invalid sampling rate {fs}"));
        let valid = |v: &f64| v.is_finite();
        let first = ch.values.iter().position(valid).unwrap_or(ch.len());
        let last = ch.values.iter().rposition(valid).unwrap_or(0);
        anyhow::ensure!(
            last > first,
            tr_fmt!("Kanal '{}' enthält zu wenige gültige Werte", "Channel '{}' has too few valid samples", ch.name)
        );
        let t0 = if fs_override.is_some() {
            ch.x_at(0) + first as f64 / fs
        } else {
            ch.x_at(first)
        };
        anyhow::ensure!(
            t0.is_finite() && (t0 + (last - first) as f64 / fs).is_finite(),
            tr_fmt!("Kanal '{}' hat keine gültige Zeitachse", "Channel '{}' has no valid time axis", ch.name)
        );

        // Randlücken abschneiden, innere Lücken überbrücken statt die Zeitachse zu stauchen.
        let samples = &ch.values[first..=last];
        let mut values = samples.to_vec();
        let mut previous = 0;
        let mut filled = 0;
        for (next, &end) in samples.iter().enumerate().skip(1).filter(|(_, v)| v.is_finite()) {
            let span = next - previous;
            let start = samples[previous];
            for (offset, sample) in values[previous + 1..next].iter_mut().enumerate() {
                let weight = (offset + 1) as f64 / span as f64;
                *sample = start * (1.0 - weight) + end * weight;
            }
            filled += span - 1;
            previous = next;
        }
        Ok(Self {
            name: ch.name.clone(),
            unit: ch.unit.clone(),
            values,
            fs,
            t0,
            processing: (filled > 0).then(|| tr_fmt!("{filled} Lückenwerte linear interpoliert", "{filled} missing samples linearly interpolated")),
        })
    }

    pub fn dt(&self) -> f64 {
        1.0 / self.fs
    }

    pub fn duration(&self) -> f64 {
        (self.values.len().saturating_sub(1)) as f64 / self.fs
    }

    pub fn time(&self) -> Vec<f64> {
        (0..self.values.len()).map(|i| self.t0 + i as f64 / self.fs).collect()
    }

    pub fn label(&self) -> String {
        let mut s = self.name.clone();
        if let Some(p) = &self.processing {
            s.push_str(&format!(" ({p})"));
        }
        s
    }

    pub fn unit_or(&self, fallback: &str) -> String {
        if self.unit.is_empty() { fallback.to_string() } else { self.unit.clone() }
    }

    pub fn y_label(&self) -> String {
        if self.unit.is_empty() {
            "Amplitude".into()
        } else {
            format!("Amplitude [{}]", self.unit)
        }
    }
}

/// Signal mit Zeitachse für Diagramme dezimiert.
pub fn time_series_plot(sig: &Signal, max_points: usize) -> crate::report::Series {
    let (x, y) = crate::dsp::decimate_minmax(&sig.time(), &sig.values, max_points);
    crate::report::Series::line(sig.label(), x, y)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::XAxis;

    #[test]
    fn signal_preparation_keeps_timestamps_across_missing_values() {
        let channel = Channel {
            name: "Spannung".into(),
            unit: "V".into(),
            comment: String::new(),
            values: vec![f64::NAN, 1.0, f64::NAN, f64::NAN, 4.0, f64::INFINITY],
            x: XAxis::Uniform { dx: 0.25, x0: 2.0 },
            x_is_time: true,
            x_unit: "s".into(),
            source_x_unit: "s".into(),
        };
        let sig = Signal::from_channel(&channel, None).unwrap();
        assert_eq!(sig.time(), [2.25, 2.5, 2.75, 3.0]);
        for (actual, expected) in sig.values.iter().zip([1.0, 2.0, 3.0, 4.0]) {
            assert!((actual - expected).abs() < 1e-12);
        }
        assert_eq!(sig.processing.as_deref(), Some("2 Lückenwerte linear interpoliert"));

        let overridden = Signal::from_channel(&channel, Some(2.0)).unwrap();
        assert_eq!(overridden.time(), [2.5, 3.0, 3.5, 4.0]);
    }
}
