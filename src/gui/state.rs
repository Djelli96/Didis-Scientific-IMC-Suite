//! Zustand der Oberfläche: geladene Dateien, Kanalauswahl, Parameter aller
//! Auswertungen, aktuelle Ergebnisse und Berichtsinhalt.

use std::sync::Arc;

use anyhow::{Result, anyhow};

use crate::analysis::{Signal, correlation, fatigue, norms, uncertainty};
use crate::data::{Dataset, RawTable, TableConfig};
use crate::dsp::{filter::FilterSpec, window::Window};
use crate::io::imc::ChannelReport;
use crate::report::{AnalysisOutput, document::ReportMeta};

pub struct LoadedData {
    pub ds: Arc<Dataset>,
    pub reports: Vec<ChannelReport>,
    /// Bei CSV/Excel: Rohtabelle, damit die Zeitspalte neu gewählt werden kann
    pub table: Option<RawTable>,
    pub table_cfg: TableConfig,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Data,
    Time,
    Frequency,
    Filter,
    Correlation,
    Vibration,
    Electrical,
    Mechanics,
    Report,
}

impl Tab {
    pub const ALL: [Tab; 9] = [
        Tab::Data,
        Tab::Time,
        Tab::Frequency,
        Tab::Filter,
        Tab::Correlation,
        Tab::Vibration,
        Tab::Electrical,
        Tab::Mechanics,
        Tab::Report,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Tab::Data => "📂 Daten",
            Tab::Time => "📈 Zeitbereich",
            Tab::Frequency => "〰 Frequenz",
            Tab::Filter => "🔧 Filter & Qualität",
            Tab::Correlation => "🔗 Korrelation",
            Tab::Vibration => "⚙ Schwingung",
            Tab::Electrical => "⚡ Strom & Spannung",
            Tab::Mechanics => "🏗 Mechanik & Ereignisse",
            Tab::Report => "📄 Bericht",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LogLevel {
    Info,
    Warn,
    Error,
}

pub struct LogLine {
    pub level: LogLevel,
    pub time: String,
    pub text: String,
}

/// Parameter aller Auswertungen (bleiben beim Tabwechsel erhalten).
pub struct Params {
    // Zeit/Frequenz
    pub window: Window,
    pub n_harmonics: usize,
    pub nperseg: usize,
    pub overlap_pct: f64,
    pub trend_window_s: f64,
    pub hist_bins: usize,
    pub peak_height: Option<f64>,
    pub peak_distance_s: f64,
    pub peak_prominence: Option<f64>,
    pub band_edges: String,
    pub octave_fraction: usize,
    pub waterfall_lines: usize,
    // Filter & Qualität
    pub filter: FilterSpec,
    pub contamination: f64,
    pub type_b: Vec<uncertainty::TypeB>,
    pub coverage_k: f64,
    // Korrelation
    pub corr_method: correlation::Method,
    // Schwingung
    pub machine_class: norms::MachineClass,
    pub f_low: f64,
    pub f_high: f64,
    pub env_f1: f64,
    pub env_f2: f64,
    pub shaft_rpm: f64,
    pub use_bearing: bool,
    pub bearing_z: f64,
    pub bearing_d: f64,
    pub bearing_dp: f64,
    pub bearing_alpha: f64,
    pub order_max: f64,
    pub order_use_tacho: bool,
    pub pulses_per_rev: f64,
    pub weighting: norms::Weighting,
    pub exposure_h: f64,
    pub din_limit_g: f64,
    // Elektrisch
    pub max_harmonic: usize,
    // Mechanik & Ereignisse
    pub rainflow_bins: usize,
    pub use_sn: bool,
    pub sn: fatigue::SnCurve,
    pub threshold: f64,
    pub threshold_above: bool,
    pub threshold_min_s: f64,
    pub step_band_pct: f64,
    pub calc_formula: String,
    pub calc_name: String,
    pub calc_unit: String,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            window: Window::Hann,
            n_harmonics: 5,
            nperseg: 1024,
            overlap_pct: 50.0,
            trend_window_s: 1.0,
            hist_bins: 50,
            peak_height: None,
            peak_distance_s: 0.0,
            peak_prominence: None,
            band_edges: "0; 10; 100; 1000".into(),
            octave_fraction: 3,
            waterfall_lines: 30,
            filter: FilterSpec::default(),
            contamination: 0.01,
            type_b: vec![uncertainty::TypeB {
                name: "Kalibrierung Sensor".into(),
                half_width: 0.0,
                distribution: uncertainty::Distribution::Normal,
            }],
            coverage_k: 2.0,
            corr_method: correlation::Method::Pearson,
            machine_class: norms::MachineClass::Iso10816_3Group2Rigid,
            f_low: 10.0,
            f_high: 1000.0,
            env_f1: 2000.0,
            env_f2: 5000.0,
            shaft_rpm: 1500.0,
            use_bearing: false,
            bearing_z: 9.0,
            bearing_d: 7.94,
            bearing_dp: 39.04,
            bearing_alpha: 0.0,
            order_max: 10.0,
            order_use_tacho: false,
            pulses_per_rev: 1.0,
            weighting: norms::Weighting::Wk,
            exposure_h: 8.0,
            din_limit_g: 10.0,
            max_harmonic: 50,
            rainflow_bins: 32,
            use_sn: false,
            sn: fatigue::SnCurve {
                slope: 5.0,
                s_ref: 1000.0,
                n_ref: 2e6,
                endurance: None,
            },
            threshold: 0.0,
            threshold_above: true,
            threshold_min_s: 0.0,
            step_band_pct: 2.0,
            calc_formula: String::new(),
            calc_name: "Rechenkanal".into(),
            calc_unit: String::new(),
        }
    }
}

pub struct AppState {
    pub files: Vec<LoadedData>,
    pub active: Option<usize>,
    pub primary: usize,
    pub secondary: usize,
    pub checked: Vec<bool>,
    pub fs_override_on: bool,
    pub fs_override: f64,
    pub tab: Tab,
    pub results: Vec<AnalysisOutput>,
    /// Zähler, damit Diagramm-IDs/Texturen bei neuen Ergebnissen erneuert werden
    pub result_generation: u64,
    pub report: Vec<AnalysisOutput>,
    pub meta: ReportMeta,
    pub include_sources: bool,
    pub include_plots: bool,
    pub log: Vec<LogLine>,
    pub p: Params,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            files: vec![],
            active: None,
            primary: 0,
            secondary: 1,
            checked: vec![],
            fs_override_on: false,
            fs_override: 1000.0,
            tab: Tab::Data,
            results: vec![],
            result_generation: 0,
            report: vec![],
            meta: ReportMeta {
                title: "Messbericht".into(),
                date: chrono::Local::now().format("%d.%m.%Y").to_string(),
                ..Default::default()
            },
            include_sources: true,
            include_plots: true,
            log: vec![],
            p: Params::default(),
        }
    }
}

impl AppState {
    pub fn log(&mut self, level: LogLevel, text: impl Into<String>) {
        self.log.push(LogLine {
            level,
            time: chrono::Local::now().format("%H:%M:%S").to_string(),
            text: text.into(),
        });
        if self.log.len() > 500 {
            self.log.drain(..100);
        }
    }

    pub fn active_data(&self) -> Option<&LoadedData> {
        self.active.and_then(|i| self.files.get(i))
    }

    pub fn dataset(&self) -> Option<Arc<Dataset>> {
        self.active_data().map(|d| d.ds.clone())
    }

    pub fn channel_names(&self) -> Vec<String> {
        self.active_data().map(|d| d.ds.channel_names()).unwrap_or_default()
    }

    pub fn fs_override(&self) -> Option<f64> {
        (self.fs_override_on && self.fs_override > 0.0).then_some(self.fs_override)
    }

    pub fn signal(&self, idx: usize) -> Result<Signal> {
        let d = self.active_data().ok_or_else(|| anyhow!("Keine Datei geladen"))?;
        let ch = d.ds.channels.get(idx).ok_or_else(|| anyhow!("Kein Kanal ausgewählt"))?;
        Signal::from_channel(ch, self.fs_override())
    }

    pub fn primary_signal(&self) -> Result<Signal> {
        self.signal(self.primary)
    }

    pub fn secondary_signal(&self) -> Result<Signal> {
        anyhow::ensure!(self.secondary != self.primary, "Bitte einen zweiten, anderen Kanal wählen (linke Leiste)");
        self.signal(self.secondary)
    }

    /// Angehakte Kanäle; ohne Auswahl der Hauptkanal.
    pub fn checked_indices(&self) -> Vec<usize> {
        let v: Vec<usize> = self.checked.iter().enumerate().filter(|(_, c)| **c).map(|(i, _)| i).collect();
        if v.is_empty() { vec![self.primary] } else { v }
    }

    pub fn checked_signals(&self) -> Result<Vec<Signal>> {
        self.checked_indices().into_iter().map(|i| self.signal(i)).collect()
    }

    /// Nach Laden/Wechsel der Datei: Auswahl an Kanalzahl anpassen.
    pub fn sync_selection(&mut self) {
        let n = self.active_data().map(|d| d.ds.channels.len()).unwrap_or(0);
        self.checked.resize(n, false);
        if self.primary >= n {
            self.primary = 0;
        }
        if self.secondary >= n || (self.secondary == self.primary && n > 1) {
            self.secondary = if n > 1 { (self.primary + 1) % n } else { 0 };
        }
    }

    pub fn set_results(&mut self, r: Vec<AnalysisOutput>) {
        self.results = r;
        self.result_generation += 1;
    }
}
