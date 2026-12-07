//! Didi's Scientific IMC Suite – Signalverarbeitung, Analyse, Visualisierung und
//! Berichterstellung für Messdaten (insbesondere imc-RAW-Dateien).
//!
//! Aufbau:
//! * [`data`]     – Datenmodell (Kanäle mit Einheit und physikalischer Zeitachse)
//! * [`io`]       – Import: IMC-RAW (eigener Parser), CSV/TXT, Excel
//! * [`dsp`]      – Grundbausteine der Signalverarbeitung (FFT, Filter, Spektren, Peaks …)
//! * [`analysis`] – fachliche Auswertungen (Statistik, Schwingung, Strom, Normen, Rainflow …)
//! * [`report`]   – Berichtsmodell, Diagramm-Rendering und Exporter (PDF, DOCX, PPTX, XLSX)
//! * [`gui`]      – egui-Oberfläche

pub mod analysis;
pub mod data;
pub mod demo;
pub mod dsp;
pub mod gui;
pub mod io;
pub mod report;

/// Name der Anwendung (Fenstertitel, Berichte, Dokumenteigenschaften).
pub const APP_NAME: &str = "Didi's Scientific IMC Suite";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
