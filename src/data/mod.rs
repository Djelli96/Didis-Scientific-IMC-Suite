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
    /// Generated channels carry a provenance prefix in the language of the job.
    pub(crate) fn is_derived(&self) -> bool {
        ["berechnet:", "gefiltert:", "calculated:", "filtered:"]
            .iter()
            .any(|prefix| self.comment.starts_with(prefix))
    }

    pub fn len(&self) -> usize {
        self.values.len()
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    /// Abtastintervall in Abszisseneinheit (Sekunden bei Zeitsignalen).
    pub fn dx(&self) -> Option<f64> {
        match &self.x {
            XAxis::Uniform { dx, .. } => (dx.is_finite() && *dx > 0.0).then_some(*dx),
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

/// Bringt zwei Kanäle auf das gemeinsame äquidistante Zeitraster über den überlappenden Zeitbereich.
///
/// Rückgabe: `(werte_a, werte_b, abtastrate)`.
pub fn align_pair(a: &Channel, b: &Channel) -> anyhow::Result<(Vec<f64>, Vec<f64>, f64)> {
    let (a, b, fs, _) = align_pair_with_time(a, b)?;
    Ok((a, b, fs))
}

/// Wie [`align_pair`], zusätzlich mit dem Zeitpunkt der ersten gemeinsamen Stützstelle.
pub(crate) fn align_pair_with_time(a: &Channel, b: &Channel) -> anyhow::Result<(Vec<f64>, Vec<f64>, f64, f64)> {
    let overlap_error = || {
        anyhow::anyhow!(tr_fmt!(
            "Kanäle '{}' und '{}' überlappen sich nicht ausreichend",
            "Channels '{}' and '{}' do not overlap sufficiently",
            a.name,
            b.name
        ))
    };
    // Schneller Pfad: identisches äquidistantes Raster
    if let (XAxis::Uniform { dx: da, x0: xa }, XAxis::Uniform { dx: db, x0: xb }) = (&a.x, &b.x)
        && da.is_finite()
        && da.recip().is_finite()
        && *da > 0.0
        && ((da - db) / da).abs() < 1e-9
    {
        let shift = (xb - xa) / da;
        if (shift - shift.round()).abs() < 1e-6 {
            let shift = shift.round() as i64;
            let (sa, sb) = if shift >= 0 {
                (shift as usize, 0usize)
            } else {
                (0usize, shift.unsigned_abs() as usize)
            };
            let n = a.len().saturating_sub(sa).min(b.len().saturating_sub(sb));
            if n < 2 {
                return Err(overlap_error());
            }
            let (va, vb) = (&a.values[sa..sa + n], &b.values[sb..sb + n]);
            if va.iter().chain(vb).all(|v| v.is_finite()) {
                return Ok((va.to_vec(), vb.to_vec(), da.recip(), a.x_at(sa)));
            }
        }
    }

    let points_a = interpolation_points(a)?;
    let points_b = interpolation_points(b)?;
    let overlap_start = points_a[0].0.max(points_b[0].0);
    let overlap_end = points_a.last().unwrap().0.min(points_b.last().unwrap().0);
    if overlap_start >= overlap_end {
        return Err(overlap_error());
    }

    let origin = a.x_at(0);
    let dx = match a.x {
        XAxis::Uniform { dx, .. } => dx,
        // Gleiche Dauer und Stichprobenzahl wie die ursprüngliche unregelmäßige Achse.
        XAxis::Explicit(_) => a.duration() / (a.len() - 1) as f64,
    };
    anyhow::ensure!(
        dx.is_finite() && dx > 0.0 && dx.recip().is_finite(),
        "{}",
        tr_fmt!("Kanal '{}' hat keine gültige Abtastung", "Channel '{}' has no valid sample rate", a.name)
    );
    let start = (((overlap_start - origin) / dx) - 1e-6).ceil() as usize;
    let end = ((((overlap_end - origin) / dx) + 1e-6).floor() as usize).min(a.len() - 1);
    if start >= end {
        return Err(overlap_error());
    }

    let mut va = Vec::with_capacity(end - start + 1);
    let mut vb = Vec::with_capacity(end - start + 1);
    let (mut ia, mut ib) = (0, 0);
    for i in start..=end {
        let t = origin + i as f64 * dx;
        va.push(interpolate_at(&points_a, &mut ia, t));
        vb.push(interpolate_at(&points_b, &mut ib, t));
    }
    Ok((va, vb, dx.recip(), origin + start as f64 * dx))
}

fn interpolation_points(channel: &Channel) -> anyhow::Result<Vec<(f64, f64)>> {
    if let XAxis::Explicit(x) = &channel.x {
        anyhow::ensure!(
            x.len() == channel.len(),
            "{}",
            tr_fmt!(
                "Kanal '{}': Anzahl Stützstellen und Werte stimmt nicht überein",
                "Channel '{}': number of X coordinates does not match the data",
                channel.name
            )
        );
    }
    let mut points = Vec::new();
    let mut previous = f64::NEG_INFINITY;
    for (i, &v) in channel.values.iter().enumerate() {
        let t = channel.x_at(i);
        anyhow::ensure!(
            t.is_finite() && t > previous,
            "{}",
            tr_fmt!(
                "Kanal '{}': Zeitachse muss endlich und streng steigend sein",
                "Channel '{}': time values must be finite and strictly increasing",
                channel.name
            )
        );
        previous = t;
        if v.is_finite() {
            points.push((t, v));
        }
    }
    anyhow::ensure!(
        points.len() >= 2,
        "{}",
        tr_fmt!(
            "Kanal '{}' enthält zu wenige gültige Werte",
            "Channel '{}' contains too few valid samples",
            channel.name
        )
    );
    Ok(points)
}

fn interpolate_at(points: &[(f64, f64)], index: &mut usize, t: f64) -> f64 {
    while *index + 2 < points.len() && points[*index + 1].0 < t {
        *index += 1;
    }
    let ((t0, a), (t1, b)) = (points[*index], points[*index + 1]);
    // Der Faktor kann wegen der Rastertoleranz an den Rändern knapp außerhalb liegen.
    let w = ((t - t0) / (t1 - t0)).clamp(0.0, 1.0);
    a * (1.0 - w) + b * w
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

    #[test]
    fn align_returns_first_actual_grid_point_and_interpolates_gaps() {
        let a = ch("a", vec![0.0, 1.0, f64::NAN, 3.0, 4.0], 1.0, 0.0);
        let b = ch("b", vec![10.0, 12.0, 14.0, 16.0], 1.0, 0.5);
        let (va, vb, fs, t0) = align_pair_with_time(&a, &b).unwrap();
        assert_eq!(va, [1.0, 2.0, 3.0]);
        assert_eq!(vb, [11.0, 13.0, 15.0]);
        assert_eq!(t0, 1.0);
        assert_eq!(fs, 1.0);
    }

    #[test]
    fn irregular_reference_is_interpolated_on_a_uniform_grid() {
        let mut a = ch("a", vec![0.0, 1.5, 2.5, 3.0], 1.0, 0.0);
        a.x = XAxis::Explicit(a.values.clone());
        let b = ch("b", vec![0.0, 1.0, 2.0, 3.0], 1.0, 0.0);
        let (va, vb, fs) = align_pair(&a, &b).unwrap();
        assert_eq!(va, [0.0, 1.0, 2.0, 3.0]);
        assert_eq!(va, vb);
        assert_eq!(fs, 1.0);
    }
}
