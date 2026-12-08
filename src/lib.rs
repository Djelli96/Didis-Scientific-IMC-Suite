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

#[macro_export]
macro_rules! tr {
    ($de:literal, $en:literal $(,)?) => {
        match $crate::locale::Language::current() {
            $crate::locale::Language::German => $de,
            $crate::locale::Language::English => $en,
        }
    };
}

macro_rules! tr_fmt {
    ($de:literal, $en:literal $($args:tt)*) => {
        match $crate::locale::Language::current() {
            $crate::locale::Language::German => format!($de $($args)*),
            $crate::locale::Language::English => format!($en $($args)*),
        }
    };
}

pub mod acceptance;
pub mod acceptance_report;
pub mod analysis;
pub mod data;
pub mod demo;
pub mod dsp;
#[cfg(feature = "gui")]
pub mod gui;
pub mod io;
#[doc(hidden)]
pub mod locale;
pub mod report;
pub mod studio;
pub mod studio_preview;

/// Name der Anwendung (Fenstertitel, Berichte, Dokumenteigenschaften).
pub const APP_NAME: &str = "Didi's Scientific IMC Suite";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
