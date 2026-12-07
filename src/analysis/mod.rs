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
        let fs = fs_override
            .or(ch.sample_rate())
            .ok_or_else(|| anyhow::anyhow!("Kanal '{}': Abtastrate unbekannt – bitte in der Kopfzeile manuell setzen", ch.name))?;
        anyhow::ensure!(fs.is_finite() && fs > 0.0, "Ungültige Abtastrate {fs}");
        let values: Vec<f64> = ch.values.iter().copied().filter(|v| v.is_finite()).collect();
        anyhow::ensure!(values.len() >= 2, "Kanal '{}' enthält zu wenige gültige Werte", ch.name);
        Ok(Self {
            name: ch.name.clone(),
            unit: ch.unit.clone(),
            values,
            fs,
            t0: ch.x_at(0),
            processing: None,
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
