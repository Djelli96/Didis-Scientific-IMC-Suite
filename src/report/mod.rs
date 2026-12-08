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
            ExportFormat::Pdf => tr!("PDF-Bericht", "PDF report"),
            ExportFormat::Docx => tr!("Word-Bericht", "Word report"),
            ExportFormat::Pptx => tr!("PowerPoint-Präsentation", "PowerPoint presentation"),
            ExportFormat::Xlsx => tr!("Excel-Arbeitsmappe", "Excel workbook"),
            ExportFormat::Text => tr!("Textbericht", "Text report"),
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
    s.push_str(&tr_fmt!("Erstellt mit {} {}\n", "Created with {} {}\n", crate::APP_NAME, crate::APP_VERSION));
    s
}

/// Erzeugt den Bericht im gewünschten Format (Format aus der Dateiendung).
pub fn export(data: &document::ReportData, path: &Path) -> Result<()> {
    let Some(fmt) = ExportFormat::from_path(path) else {
        bail!("{}", tr_fmt!("Unbekanntes Exportformat: {}", "Unknown export format: {}", path.display()));
    };
    if fmt == ExportFormat::Text {
        crate::io::write_atomic(path, |temp| Ok(std::fs::write(temp, to_text(data))?))?;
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

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Read};

    use calamine::{Data, Reader, Xlsx};

    use super::*;
    use crate::locale::Language;

    #[test]
    fn english_reports_localize_labels_without_altering_user_content() {
        Language::English.set();
        let subject = "Prüfling A";
        let data = document::ReportData {
            meta: document::ReportMeta {
                test_object: subject.into(),
                ..Default::default()
            },
            sources: vec![Table::key_values("Sensor", vec![("Voltage", 1.25.into(), "V")])],
            ..Default::default()
        };
        let report = document::compose(&data).unwrap();
        let text = to_text(&data);
        assert!(text.contains(&format!("Test specimen / measurement object: {subject}")));
        assert!(text.contains("1.25"));

        for (bytes, entry) in [
            (docx::render(&data, &report).unwrap(), "word/document.xml"),
            (pptx::render(&data, &report).unwrap(), "ppt/slides/slide1.xml"),
        ] {
            let mut xml = String::new();
            let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
            zip.by_name(entry).unwrap().read_to_string(&mut xml).unwrap();
            assert!(xml.contains("Measurement report"));
            assert!(xml.contains(subject));
        }

        let bytes = xlsx::render(&data, &report).unwrap();
        let mut workbook = Xlsx::new(Cursor::new(bytes)).unwrap();
        let overview = workbook.worksheet_range("Overview").unwrap();
        assert_eq!(overview.get_value((3, 1)), Some(&Data::String(subject.into())));
        assert!(workbook.worksheet_range("Data sources").is_ok());
    }
}
