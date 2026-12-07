//! Datenmodell: Kanäle mit physikalischen Werten, Einheit und Zeitachse in Sekunden.

pub mod table;
pub mod units;

use std::path::PathBuf;

pub use table::{RawTable, TableConfig};

/// Abszisse eines Kanals. Bei Zeitsignalen immer in **Sekunden**.
#[derive(Clone, Debug, PartialEq)]
pub enum XAxis {
    /// Äquidistant: `x[i] = x0 + i * dx`
    Uniform { dx: f64, x0: f64 },
    /// Explizite Stützstellen (z. B. aus einer Zeit-Spalte oder XY-Kanal)
    Explicit(Vec<f64>),
}

#[derive(Clone, Debug)]
pub struct Channel {
    pub name: String,
    /// Einheit der Messwerte (z. B. `V`, `mV`, `m/s²`)
    pub unit: String,
    pub comment: String,
    /// Physikalische Messwerte (bereits mit Faktor/Offset skaliert)
    pub values: Vec<f64>,
    pub x: XAxis,
    /// `true`, wenn die Abszisse eine Zeit ist (dann in Sekunden). Bei Spektren z. B. Hz.
    pub x_is_time: bool,
    /// Einheit der Abszisse nach Normierung (`s` bei Zeitsignalen)
    pub x_unit: String,
    /// Einheit der Abszisse so, wie sie in der Quelldatei stand (z. B. `ms`)
    pub source_x_unit: String,
}

impl Channel {
    pub fn len(&self) -> usize {
        self.values.len()
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    /// Abtastintervall in Abszisseneinheit (Sekunden bei Zeitsignalen).
    pub fn dx(&self) -> Option<f64> {
        match &self.x {
            XAxis::Uniform { dx, .. } => (*dx > 0.0).then_some(*dx),
            XAxis::Explicit(x) => median_step(x),
        }
    }

    /// Abtastrate in Hz – nur für Zeitsignale.
    pub fn sample_rate(&self) -> Option<f64> {
        if !self.x_is_time {
            return None;
        }
        self.dx().map(|dx| 1.0 / dx)
    }

    /// Abweichung der Abtastschritte vom Median (relativ). 0 bei äquidistanten Daten.
    pub fn sampling_irregularity(&self) -> f64 {
        match &self.x {
            XAxis::Uniform { .. } => 0.0,
            XAxis::Explicit(x) => {
                let Some(med) = median_step(x) else { return 0.0 };
                x.windows(2).map(|w| ((w[1] - w[0]) - med).abs() / med).fold(0.0, f64::max)
            }
        }
    }

    pub fn x_at(&self, i: usize) -> f64 {
        match &self.x {
            XAxis::Uniform { dx, x0 } => x0 + i as f64 * dx,
            XAxis::Explicit(x) => x.get(i).copied().unwrap_or(f64::NAN),
        }
    }

    pub fn x_values(&self) -> Vec<f64> {
        match &self.x {
            XAxis::Uniform { dx, x0 } => (0..self.values.len()).map(|i| x0 + i as f64 * dx).collect(),
            XAxis::Explicit(x) => x.clone(),
        }
    }

    pub fn duration(&self) -> f64 {
        if self.values.len() < 2 {
            return 0.0;
        }
        self.x_at(self.values.len() - 1) - self.x_at(0)
    }

    /// Anzeigename mit Einheit, z. B. `xl [V]`
    pub fn label(&self) -> String {
        if self.unit.is_empty() {
            self.name.clone()
        } else {
            format!("{} [{}]", self.name, self.unit)
        }
    }
}

/// Ein geladener Datensatz (eine Datei).
#[derive(Clone, Debug, Default)]
pub struct Dataset {
    pub source: PathBuf,
    /// z. B. `IMC RAW`, `CSV`, `Excel`
    pub format: String,
    pub channels: Vec<Channel>,
    /// Hinweise beim Import (Warnungen, Umrechnungen) – werden in der GUI angezeigt.
    pub notes: Vec<String>,
    pub trigger_time: Option<String>,
}

impl Dataset {
    pub fn channel_names(&self) -> Vec<String> {
        self.channels.iter().map(|c| c.name.clone()).collect()
    }

    pub fn find(&self, name: &str) -> Option<&Channel> {
        self.channels.iter().find(|c| c.name == name)
    }

    /// Kanal-Suche ohne Beachtung von Groß-/Kleinschreibung und Leerzeichen.
    pub fn find_loose(&self, name: &str) -> Option<&Channel> {
        let key = name.trim().to_lowercase();
        self.channels.iter().find(|c| c.name.trim().to_lowercase() == key)
    }
}

/// Median der Schrittweiten einer Stützstellenfolge.
pub fn median_step(x: &[f64]) -> Option<f64> {
    if x.len() < 2 {
        return None;
    }
    let mut d: Vec<f64> = x.windows(2).map(|w| w[1] - w[0]).filter(|v| v.is_finite()).collect();
    if d.is_empty() {
        return None;
    }
    d.sort_by(|a, b| a.total_cmp(b));
    let m = d[d.len() / 2];
    (m > 0.0).then_some(m)
}

/// Bringt zwei Kanäle auf ein gemeinsames, äquidistantes Zeitraster (das von `a`)
/// über den überlappenden Zeitbereich. Notwendig für Kreuzkorrelation und
/// Korrelationsmatrix, wenn Kanäle unterschiedlich lang sind, später starten oder
/// unterschiedliche Abtastraten haben.
///
/// Rückgabe: `(werte_a, werte_b, abtastrate)`.
pub fn align_pair(a: &Channel, b: &Channel) -> anyhow::Result<(Vec<f64>, Vec<f64>, f64)> {
    let dx = a.dx().ok_or_else(|| anyhow::anyhow!("Kanal '{}' hat keine gültige Abtastung", a.name))?;
    // Schneller Pfad: identisches äquidistantes Raster
    if let (XAxis::Uniform { dx: da, x0: xa }, XAxis::Uniform { dx: db, x0: xb }) = (&a.x, &b.x)
        && ((da - db) / da).abs() < 1e-9
    {
        let shift = (xb - xa) / da;
        if (shift - shift.round()).abs() < 1e-6 {
            let shift = shift.round() as i64;
            let (sa, sb) = if shift >= 0 { (shift as usize, 0usize) } else { (0usize, (-shift) as usize) };
            let n = a.len().saturating_sub(sa).min(b.len().saturating_sub(sb));
            anyhow::ensure!(n >= 2, "Kanäle '{}' und '{}' überlappen zeitlich nicht", a.name, b.name);
            return Ok((a.values[sa..sa + n].to_vec(), b.values[sb..sb + n].to_vec(), 1.0 / da));
        }
    }
    // Allgemeiner Pfad: b linear auf das Raster von a interpolieren
    let xa = a.x_values();
    let xb = b.x_values();
    let (bmin, bmax) = (xb.first().copied().unwrap_or(f64::NAN), xb.last().copied().unwrap_or(f64::NAN));
    let mut va = Vec::new();
    let mut vb = Vec::new();
    let mut j = 0usize;
    for (i, &t) in xa.iter().enumerate() {
        if !(t >= bmin && t <= bmax) {
            continue;
        }
        while j + 1 < xb.len() && xb[j + 1] < t {
            j += 1;
        }
        let v = if j + 1 < xb.len() {
            let (t0, t1) = (xb[j], xb[j + 1]);
            let w = if t1 > t0 { (t - t0) / (t1 - t0) } else { 0.0 };
            b.values[j] * (1.0 - w) + b.values[j + 1] * w
        } else {
            b.values[j]
        };
        if v.is_finite() && a.values[i].is_finite() {
            va.push(a.values[i]);
            vb.push(v);
        }
    }
    anyhow::ensure!(va.len() >= 2, "Kanäle '{}' und '{}' überlappen zeitlich nicht", a.name, b.name);
    Ok((va, vb, 1.0 / dx))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ch(name: &str, values: Vec<f64>, dx: f64, x0: f64) -> Channel {
        Channel {
            name: name.into(),
            unit: "V".into(),
            comment: String::new(),
            values,
            x: XAxis::Uniform { dx, x0 },
            x_is_time: true,
            x_unit: "s".into(),
            source_x_unit: "s".into(),
        }
    }

    #[test]
    fn align_shifted_uniform() {
        let a = ch("a", (0..10).map(|i| i as f64).collect(), 0.1, 0.0);
        let b = ch("b", (0..10).map(|i| i as f64 * 10.0).collect(), 0.1, 0.3);
        let (va, vb, fs) = align_pair(&a, &b).unwrap();
        assert_eq!(va.len(), 7);
        assert_eq!(va[0], 3.0);
        assert_eq!(vb[0], 0.0);
        assert!((fs - 10.0).abs() < 1e-9);
    }

    #[test]
    fn align_resample() {
        let a = ch("a", vec![0.0; 11], 0.1, 0.0);
        let b = ch("b", (0..6).map(|i| i as f64).collect(), 0.2, 0.0);
        let (_va, vb, _) = align_pair(&a, &b).unwrap();
        assert_eq!(vb.len(), 11);
        assert!((vb[1] - 0.5).abs() < 1e-12);
    }
}
