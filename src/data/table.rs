//! Tabellarische Rohdaten (CSV/TXT/Excel) und deren Umwandlung in Kanäle.
//!
//! Tabellen haben – anders als IMC-Dateien – keine verlässliche Metainformation zur
//! Zeitachse. Deshalb wird die Zeit-Spalte samt Einheit (s/ms/µs) explizit gewählt
//! bzw. aus dem Spaltenkopf erkannt. Ohne Zeit-Spalte gilt die eingegebene Abtastrate.

use std::path::PathBuf;

use super::{Channel, Dataset, XAxis, units};

#[derive(Clone, Debug, Default)]
pub struct RawTable {
    pub source: PathBuf,
    pub format: String,
    pub headers: Vec<String>,
    /// Einheit je Spalte (aus Einheitenzeile oder `[..]` im Kopf), sonst leer
    pub units: Vec<String>,
    /// Spaltenweise Werte; nicht numerische Zellen sind `NaN`
    pub columns: Vec<Vec<f64>>,
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TableConfig {
    /// Index der Zeit-Spalte; `None` = Zeilenindex mit `fallback_rate`
    pub time_column: Option<usize>,
    /// Umrechnungsfaktor der Zeit-Spalte in Sekunden (1.0 = s, 1e-3 = ms …)
    pub time_unit_seconds: f64,
    /// Abtastrate in Hz, wenn keine Zeit-Spalte gewählt ist
    pub fallback_rate: f64,
}

impl Default for TableConfig {
    fn default() -> Self {
        Self {
            time_column: None,
            time_unit_seconds: 1.0,
            fallback_rate: 1000.0,
        }
    }
}

impl RawTable {
    pub fn n_rows(&self) -> usize {
        self.columns.iter().map(|c| c.len()).max().unwrap_or(0)
    }

    /// Schlägt eine sinnvolle Konfiguration vor: Zeit-Spalte anhand des Kopfes bzw.
    /// streng monoton steigender erster Spalte, Zeiteinheit aus dem Kopf.
    pub fn suggest_config(&self) -> TableConfig {
        let mut cfg = TableConfig::default();
        let candidate = self
            .headers
            .iter()
            .position(|h| units::looks_like_time_header(h))
            .or_else(|| (self.columns.len() > 1 && is_strictly_increasing(&self.columns[0])).then_some(0));
        if let Some(idx) = candidate
            && is_strictly_increasing(&self.columns[idx])
        {
            cfg.time_column = Some(idx);
            let unit_hint = units::detect_time_unit_in_header(&self.headers[idx])
                .map(|(_, f)| f)
                .or_else(|| units::time_unit_to_seconds(&self.units[idx]));
            cfg.time_unit_seconds = unit_hint.unwrap_or(1.0);
        }
        cfg
    }

    pub fn to_dataset(&self, cfg: &TableConfig) -> anyhow::Result<Dataset> {
        anyhow::ensure!(
            !self.columns.is_empty(),
            tr!("Die Tabelle enthält keine numerischen Spalten", "The table has no numeric columns")
        );
        let mut ds = Dataset {
            source: self.source.clone(),
            format: self.format.clone(),
            notes: self.notes.clone(),
            ..Default::default()
        };

        let time: Option<Vec<f64>> = match cfg.time_column {
            Some(i) => {
                anyhow::ensure!(i < self.columns.len(), tr!("Ungültige Zeit-Spalte", "Invalid time column"));
                anyhow::ensure!(
                    cfg.time_unit_seconds.is_finite() && cfg.time_unit_seconds > 0.0,
                    tr!("Ungültige Zeiteinheit", "Invalid time unit")
                );
                let time: Vec<f64> = self.columns[i].iter().map(|v| v * cfg.time_unit_seconds).collect();
                anyhow::ensure!(
                    is_strictly_increasing(&time),
                    tr!(
                        "Die Zeit-Spalte muss mindestens zwei gültige, streng steigende Zeitwerte enthalten",
                        "The time column must contain at least two valid, strictly increasing timestamps"
                    )
                );
                Some(time)
            }
            None => {
                anyhow::ensure!(
                    cfg.fallback_rate.is_finite() && cfg.fallback_rate > 0.0 && cfg.fallback_rate.recip().is_finite(),
                    tr!("Abtastrate muss endlich und > 0 sein", "Sample rate must be finite and greater than zero")
                );
                None
            }
        };

        for (ci, col) in self.columns.iter().enumerate() {
            if Some(ci) == cfg.time_column {
                continue;
            }
            let ch = match &time {
                Some(t) => {
                    // Lücken mit bekanntem Zeitpunkt bleiben im Raster für spätere Interpolation.
                    if t.iter().zip(col).any(|(x, y)| !x.is_finite() && y.is_finite()) {
                        ds.warn_import(tr_fmt!(
                            "Kanal '{}': Messwerte ohne gültigen Zeitstempel wurden ausgelassen.",
                            "Channel '{}': samples without a valid timestamp were skipped.",
                            self.headers[ci]
                        ));
                    }
                    let (mut xs, mut vs): (Vec<_>, Vec<_>) = t.iter().copied().zip(col.iter().copied()).filter(|(t, _)| t.is_finite()).unzip();
                    let Some(first) = vs.iter().position(|v| v.is_finite()) else {
                        continue;
                    };
                    let last = vs.iter().rposition(|v| v.is_finite()).unwrap();
                    if first == last {
                        continue;
                    }
                    xs.truncate(last + 1);
                    vs.truncate(last + 1);
                    xs.drain(..first);
                    vs.drain(..first);
                    let x = uniform_if_possible(xs);
                    make_channel(&self.headers[ci], &self.units[ci], vs, x)
                }
                None => {
                    let Some((first, vs)) = fill_gaps(col, &mut ds.notes, &self.headers[ci]) else {
                        continue;
                    };
                    make_channel(
                        &self.headers[ci],
                        &self.units[ci],
                        vs,
                        XAxis::Uniform {
                            dx: 1.0 / cfg.fallback_rate,
                            x0: first as f64 / cfg.fallback_rate,
                        },
                    )
                }
            };
            if ch.sampling_irregularity() > 0.01 {
                ds.notes.push(tr_fmt!(
                    "Kanal '{}': Zeitachse nicht äquidistant (max. Abweichung {:.1} %). FFT/PSD verwenden die mittlere Abtastrate.",
                    "Channel '{}': time axis is unevenly spaced (max. deviation {:.1}%). FFT/PSD use the average sample rate.",
                    ch.name,
                    ch.sampling_irregularity() * 100.0
                ));
            }
            ds.channels.push(ch);
        }
        anyhow::ensure!(!ds.channels.is_empty(), tr!("Keine auswertbaren Kanäle gefunden", "No usable channels found"));
        if let Some(i) = cfg.time_column {
            ds.notes.push(tr_fmt!(
                "Zeitachse aus Spalte '{}' (Einheit → Sekunden mit Faktor {}).",
                "Time axis from column '{}' (unit converted to seconds using factor {}).",
                self.headers[i],
                cfg.time_unit_seconds
            ));
        } else {
            ds.warn_import(tr_fmt!(
                "Keine Zeit-Spalte: Abtastrate {} Hz angenommen.",
                "No time column: assumed a sample rate of {} Hz.",
                cfg.fallback_rate
            ));
        }
        Ok(ds)
    }
}

fn make_channel(name: &str, unit: &str, values: Vec<f64>, x: XAxis) -> Channel {
    Channel {
        name: name.to_string(),
        unit: unit.to_string(),
        comment: String::new(),
        values,
        x,
        x_is_time: true,
        x_unit: "s".into(),
        source_x_unit: "s".into(),
        metadata: Default::default(),
    }
}

/// Wandelt explizite Stützstellen in eine äquidistante Achse um, wenn sie es sind.
fn uniform_if_possible(xs: Vec<f64>) -> XAxis {
    if let Some(step) = super::median_step(&xs) {
        let regular = xs.windows(2).all(|w| (((w[1] - w[0]) - step) / step).abs() < 1e-6);
        if regular {
            return XAxis::Uniform { dx: step, x0: xs[0] };
        }
    }
    XAxis::Explicit(xs)
}

/// Entfernt führende/abschließende Lücken; innere Lücken werden linear interpoliert,
/// damit die Zeitzuordnung bei fester Abtastrate erhalten bleibt.
fn fill_gaps(col: &[f64], notes: &mut Vec<String>, name: &str) -> Option<(usize, Vec<f64>)> {
    let first = col.iter().position(|v| v.is_finite())?;
    let last = col.iter().rposition(|v| v.is_finite())?;
    let mut v: Vec<f64> = col[first..=last].to_vec();
    let mut filled = 0usize;
    let mut i = 0;
    while i < v.len() {
        if !v[i].is_finite() {
            let start = i;
            while i < v.len() && !v[i].is_finite() {
                i += 1;
            }
            let (a, b) = (v[start - 1], v[i]);
            let n = (i - start + 1) as f64;
            for (k, item) in v[start..i].iter_mut().enumerate() {
                *item = a + (b - a) * (k as f64 + 1.0) / n;
            }
            filled += i - start;
        }
        i += 1;
    }
    if filled > 0 {
        notes.push(tr_fmt!(
            "Kanal '{name}': {filled} fehlende Werte linear interpoliert.",
            "Channel '{name}': linearly interpolated {filled} missing samples."
        ));
    }
    if first > 0 {
        notes.push(tr_fmt!(
            "Kanal '{name}': beginnt erst in Datenzeile {}.",
            "Channel '{name}': first valid sample is in data row {}.",
            first + 1
        ));
    }
    (v.len() >= 2).then_some((first, v))
}

fn is_strictly_increasing(v: &[f64]) -> bool {
    let finite: Vec<f64> = v.iter().copied().filter(|x| x.is_finite()).collect();
    finite.len() >= 2 && finite.windows(2).all(|w| w[1] > w[0])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ms_time_column_gives_correct_rate() {
        let t = RawTable {
            headers: vec!["Zeit [ms]".into(), "U".into()],
            units: vec![String::new(), "V".into()],
            columns: vec![vec![0.0, 0.5, 1.0, 1.5], vec![1.0, 2.0, 3.0, 4.0]],
            ..Default::default()
        };
        let cfg = t.suggest_config();
        assert_eq!(cfg.time_column, Some(0));
        assert_eq!(cfg.time_unit_seconds, 1e-3);
        let ds = t.to_dataset(&cfg).unwrap();
        let fs = ds.channels[0].sample_rate().unwrap();
        assert!((fs - 2000.0).abs() < 1e-6, "fs = {fs}");
    }

    #[test]
    fn gaps_are_interpolated() {
        let t = RawTable {
            headers: vec!["a".into(), "b".into()],
            units: vec![String::new(); 2],
            columns: vec![vec![0.0; 5], vec![f64::NAN, 1.0, f64::NAN, 3.0, f64::NAN]],
            ..Default::default()
        };
        let ds = t.to_dataset(&TableConfig::default()).unwrap();
        assert_eq!(ds.channels[1].values, vec![1.0, 2.0, 3.0]);
        assert_eq!(ds.channels[1].x_at(0), ds.channels[0].x_at(1));
    }

    #[test]
    fn non_monotonic_time_column_is_rejected() {
        let t = RawTable {
            headers: vec!["Zeit".into(), "U".into()],
            units: vec!["s".into(), "V".into()],
            columns: vec![vec![0.0, 0.5, 0.25, 1.0], vec![1.0, 2.0, 3.0, 4.0]],
            ..Default::default()
        };
        assert!(
            t.to_dataset(&TableConfig {
                time_column: Some(0),
                ..Default::default()
            })
            .is_err()
        );
    }

    #[test]
    fn time_column_keeps_timestamps_of_interior_gaps() {
        let t = RawTable {
            headers: vec!["Zeit".into(), "U".into()],
            units: vec!["s".into(), "V".into()],
            columns: vec![vec![0.0, 0.5, 1.0, 1.5], vec![f64::NAN, 1.0, f64::NAN, 3.0]],
            ..Default::default()
        };
        let ds = t.to_dataset(&t.suggest_config()).unwrap();
        let ch = &ds.channels[0];
        assert_eq!(ch.x_values(), [0.5, 1.0, 1.5]);
        assert!(ch.values[1].is_nan());
    }
}
