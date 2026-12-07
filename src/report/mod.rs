//! Berichtsmodell, Diagramm-Rendering und Exporter.
//!
//! Ablauf: Analysen liefern [`AnalysisOutput`]s → [`document::ReportData`] →
//! [`document::compose`] rendert alle Diagramme einmal → PDF/DOCX/PPTX/XLSX.

pub mod document;
pub mod docx;
pub mod model;
pub mod pdf;
pub mod plots;
pub mod pptx;
pub mod xlsx;

use std::path::Path;

use anyhow::{Result, bail};

pub use model::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportFormat {
    Pdf,
    Docx,
    Pptx,
    Xlsx,
    Text,
}

impl ExportFormat {
    pub const ALL: [ExportFormat; 5] = [
        ExportFormat::Pdf,
        ExportFormat::Docx,
        ExportFormat::Pptx,
        ExportFormat::Xlsx,
        ExportFormat::Text,
    ];

    pub fn name(self) -> &'static str {
        match self {
            ExportFormat::Pdf => "PDF-Bericht",
            ExportFormat::Docx => "Word-Bericht",
            ExportFormat::Pptx => "PowerPoint-Präsentation",
            ExportFormat::Xlsx => "Excel-Arbeitsmappe",
            ExportFormat::Text => "Textbericht",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            ExportFormat::Pdf => "pdf",
            ExportFormat::Docx => "docx",
            ExportFormat::Pptx => "pptx",
            ExportFormat::Xlsx => "xlsx",
            ExportFormat::Text => "txt",
        }
    }

    pub fn from_path(p: &Path) -> Option<Self> {
        let e = p.extension()?.to_str()?.to_lowercase();
        Self::ALL.into_iter().find(|f| f.extension() == e)
    }
}

/// Textfassung aller Abschnitte.
pub fn to_text(data: &document::ReportData) -> String {
    let mut s = format!("{}\n{}\n\n", data.meta.title, "=".repeat(data.meta.title.chars().count().max(10)));
    for (k, v) in data.meta.rows() {
        s.push_str(&format!("{k}: {v}\n"));
    }
    s.push('\n');
    for t in &data.sources {
        s.push_str(&t.to_text(usize::MAX));
        s.push('\n');
    }
    for sec in &data.sections {
        s.push_str(&sec.to_text());
        s.push('\n');
    }
    s.push_str(&format!("Erstellt mit {} {}\n", crate::APP_NAME, crate::APP_VERSION));
    s
}

/// Erzeugt den Bericht im gewünschten Format (Format aus der Dateiendung).
pub fn export(data: &document::ReportData, path: &Path) -> Result<()> {
    let Some(fmt) = ExportFormat::from_path(path) else {
        bail!("Unbekanntes Exportformat: {}", path.display());
    };
    if fmt == ExportFormat::Text {
        std::fs::write(path, to_text(data))?;
        return Ok(());
    }
    let composed = document::compose(data)?;
    match fmt {
        ExportFormat::Pdf => pdf::export(data, &composed, path),
        ExportFormat::Docx => docx::export(data, &composed, path),
        ExportFormat::Pptx => pptx::export(data, &composed, path),
        ExportFormat::Xlsx => xlsx::export(data, &composed, path),
        ExportFormat::Text => unreachable!(),
    }
}
