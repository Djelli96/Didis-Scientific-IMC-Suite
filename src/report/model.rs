//! Gemeinsames Ergebnismodell: Jede Analyse liefert ein [`AnalysisOutput`] mit
//! Tabellen und Diagrammbeschreibungen ([`PlotSpec`]). Dieselben Daten werden in der
//! Oberfläche angezeigt und von allen Exportern (PDF, DOCX, PPTX, XLSX) verwendet.

use std::fmt::Write as _;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Num(f64),
    Int(i64),
    Text(String),
    Bool(bool),
}

impl Value {
    pub fn display(&self) -> String {
        match self {
            Value::Num(v) => fmt_num(*v),
            Value::Int(v) => v.to_string(),
            Value::Text(s) => s.clone(),
            Value::Bool(b) => {
                if *b {
                    tr!("ja", "yes").into()
                } else {
                    tr!("nein", "no").into()
                }
            }
        }
    }
}

impl From<f64> for Value {
    fn from(v: f64) -> Self {
        Value::Num(v)
    }
}
impl From<usize> for Value {
    fn from(v: usize) -> Self {
        Value::Int(v as i64)
    }
}
impl From<i32> for Value {
    fn from(v: i32) -> Self {
        Value::Int(v as i64)
    }
}
impl From<i64> for Value {
    fn from(v: i64) -> Self {
        Value::Int(v)
    }
}
impl From<&str> for Value {
    fn from(v: &str) -> Self {
        Value::Text(v.to_string())
    }
}
impl From<String> for Value {
    fn from(v: String) -> Self {
        Value::Text(v)
    }
}
impl From<bool> for Value {
    fn from(v: bool) -> Self {
        Value::Bool(v)
    }
}

/// Zahl mit bis zu 6 signifikanten Stellen und lokalisiertem Dezimaltrennzeichen.
pub fn fmt_num(v: f64) -> String {
    if v.is_nan() {
        return "–".into();
    }
    if v.is_infinite() {
        return if v > 0.0 { "∞".into() } else { "-∞".into() };
    }
    if v == 0.0 {
        return "0".into();
    }
    let a = v.abs();
    let s = if !(1e-3..1e6).contains(&a) {
        let s = format!("{v:.4e}");
        // 1.2340e-5 → 1,234e-5
        let (m, e) = s.split_once('e').unwrap();
        let m = trim_zeros(m);
        format!("{m}e{e}")
    } else {
        let digits = (6 - (a.log10().floor() as i32 + 1)).clamp(0, 9) as usize;
        trim_zeros(&format!("{v:.digits$}"))
    };
    if crate::locale::Language::current() == crate::locale::Language::German {
        s.replace('.', ",")
    } else {
        s
    }
}

fn trim_zeros(s: &str) -> String {
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        s.to_string()
    }
}

#[derive(Clone, Debug, Default)]
pub struct Table {
    pub title: String,
    pub headers: Vec<String>,
    pub rows: Vec<Vec<Value>>,
    pub note: Option<String>,
}

impl Table {
    pub fn new(title: impl Into<String>, headers: &[&str]) -> Self {
        Self {
            title: title.into(),
            headers: headers.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        }
    }

    /// Zweispaltige Tabelle „Kennwert | Wert | Einheit“.
    pub fn key_values(title: impl Into<String>, rows: Vec<(&str, Value, &str)>) -> Self {
        let mut t = Table::new(title, &[tr!("Kennwert", "Metric"), tr!("Wert", "Value"), tr!("Einheit", "Unit")]);
        for (k, v, u) in rows {
            t.rows.push(vec![Value::Text(k.to_string()), v, Value::Text(u.to_string())]);
        }
        t
    }

    pub fn push(&mut self, row: Vec<Value>) {
        self.rows.push(row);
    }

    pub fn with_note(mut self, note: impl Into<String>) -> Self {
        self.note = Some(note.into());
        self
    }

    /// Als ausgerichteter Text (für die Ergebnisanzeige).
    pub fn to_text(&self, max_rows: usize) -> String {
        let mut cells: Vec<Vec<String>> = vec![self.headers.clone()];
        for r in self.rows.iter().take(max_rows) {
            cells.push(r.iter().map(|v| v.display()).collect());
        }
        let ncol = self.headers.len();
        let widths: Vec<usize> = (0..ncol)
            .map(|c| cells.iter().map(|r| r.get(c).map(|s| s.chars().count()).unwrap_or(0)).max().unwrap_or(0))
            .collect();
        let mut out = String::new();
        if !self.title.is_empty() {
            let _ = writeln!(out, "── {} ──", self.title);
        }
        for (i, r) in cells.iter().enumerate() {
            for (c, w) in widths.iter().enumerate() {
                let s = r.get(c).cloned().unwrap_or_default();
                let pad = w - s.chars().count();
                let _ = write!(out, "{}{}  ", s, " ".repeat(pad));
            }
            out.push('\n');
            if i == 0 {
                let _ = writeln!(out, "{}", "─".repeat(widths.iter().sum::<usize>() + 2 * ncol));
            }
        }
        if self.rows.len() > max_rows {
            let _ = writeln!(out, "{}", tr_fmt!("… {} weitere Zeilen", "… {} more rows", self.rows.len() - max_rows));
        }
        if let Some(n) = &self.note {
            let _ = writeln!(out, "{}", tr_fmt!("Hinweis: {n}", "Note: {n}"));
        }
        out
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeriesStyle {
    Line,
    Points,
    Bars,
    Stems,
}

#[derive(Clone, Debug)]
pub struct Series {
    pub name: String,
    pub x: Vec<f64>,
    pub y: Vec<f64>,
    pub style: SeriesStyle,
}

impl Series {
    pub fn line(name: impl Into<String>, x: Vec<f64>, y: Vec<f64>) -> Self {
        Self {
            name: name.into(),
            x,
            y,
            style: SeriesStyle::Line,
        }
    }
    pub fn with_style(mut self, style: SeriesStyle) -> Self {
        self.style = style;
        self
    }
}

#[derive(Clone, Debug, Default)]
pub struct BoxStats {
    pub min: f64,
    pub q1: f64,
    pub median: f64,
    pub q3: f64,
    pub max: f64,
    pub whisker_lo: f64,
    pub whisker_hi: f64,
    pub mean: f64,
}

#[derive(Clone, Debug)]
pub enum PlotSpec {
    Xy {
        title: String,
        x_label: String,
        y_label: String,
        series: Vec<Series>,
        log_x: bool,
        log_y: bool,
        /// Senkrechte Markierungen (z. B. Lagerfrequenzen)
        vlines: Vec<(f64, String)>,
        /// Waagrechte Markierungen (z. B. Grenzwerte)
        hlines: Vec<(f64, String)>,
    },
    Heatmap {
        title: String,
        x_label: String,
        y_label: String,
        z_label: String,
        x: Vec<f64>,
        y: Vec<f64>,
        /// `z[y_index][x_index]`
        z: Vec<Vec<f64>>,
        log_y: bool,
    },
    Boxes {
        title: String,
        y_label: String,
        items: Vec<(String, BoxStats)>,
    },
    Matrix {
        title: String,
        labels: Vec<String>,
        values: Vec<Vec<f64>>,
    },
}

impl PlotSpec {
    pub fn title(&self) -> &str {
        match self {
            PlotSpec::Xy { title, .. } | PlotSpec::Heatmap { title, .. } | PlotSpec::Boxes { title, .. } | PlotSpec::Matrix { title, .. } => title,
        }
    }

    pub fn xy(title: impl Into<String>, x_label: impl Into<String>, y_label: impl Into<String>, series: Vec<Series>) -> Self {
        PlotSpec::Xy {
            title: title.into(),
            x_label: x_label.into(),
            y_label: y_label.into(),
            series,
            log_x: false,
            log_y: false,
            vlines: vec![],
            hlines: vec![],
        }
    }

    pub fn log_y(mut self) -> Self {
        if let PlotSpec::Xy { log_y, .. } | PlotSpec::Heatmap { log_y, .. } = &mut self {
            *log_y = true;
        }
        self
    }

    pub fn log_x(mut self) -> Self {
        if let PlotSpec::Xy { log_x, .. } = &mut self {
            *log_x = true;
        }
        self
    }

    pub fn with_vlines(mut self, lines: Vec<(f64, String)>) -> Self {
        if let PlotSpec::Xy { vlines, .. } = &mut self {
            *vlines = lines;
        }
        self
    }

    pub fn with_hlines(mut self, lines: Vec<(f64, String)>) -> Self {
        if let PlotSpec::Xy { hlines, .. } = &mut self {
            *hlines = lines;
        }
        self
    }
}

/// Ergebnis einer Analyse.
#[derive(Clone, Debug, Default)]
pub struct AnalysisOutput {
    /// Berichtskapitel, z. B. „Frequenzanalyse“
    pub section: String,
    pub title: String,
    pub channel: String,
    /// Kurze Aussagen für Anzeige und Bericht
    pub summary: Vec<String>,
    pub tables: Vec<Table>,
    pub plots: Vec<PlotSpec>,
    /// Vollständige Datenreihen für den Excel-Export (z. B. ganzes Spektrum)
    pub data: Vec<DataBlock>,
}

/// Spaltendaten für Excel (mit Diagramm).
#[derive(Clone, Debug)]
pub struct DataBlock {
    pub name: String,
    pub columns: Vec<(String, Vec<f64>)>,
    /// Diagramm aus Spalte 0 (x) gegen Spalten 1.. (y)
    pub chart: bool,
    pub log_y: bool,
}

impl AnalysisOutput {
    pub fn new(section: &str, title: impl Into<String>, channel: impl Into<String>) -> Self {
        Self {
            section: section.into(),
            title: title.into(),
            channel: channel.into(),
            ..Default::default()
        }
    }

    pub fn to_text(&self) -> String {
        let mut s = format!("═══ {} ({}) ═══\n", self.title, self.channel);
        for l in &self.summary {
            let _ = writeln!(s, "• {l}");
        }
        if !self.summary.is_empty() {
            s.push('\n');
        }
        for t in &self.tables {
            s.push_str(&t.to_text(60));
            s.push('\n');
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn number_format() {
        assert_eq!(fmt_num(1.5), "1,5");
        assert_eq!(fmt_num(1234.56789), "1234,57");
        assert_eq!(fmt_num(0.000012345), "1,2345e-5");
        assert_eq!(fmt_num(-0.25), "-0,25");
        assert_eq!(fmt_num(50.0), "50");
        assert_eq!(fmt_num(f64::NAN), "–");
    }
}
