//! Datei-Import.
//!
//! Die Erkennung erfolgt am **Inhalt**, nicht an der Endung: Eine `.raw`/`.dat`-Datei,
//! die mit `|CF,` beginnt, ist eine IMC-Datei und wird ausschließlich vom IMC-Parser
//! gelesen. Es gibt bewusst keinen „Binär-Fallback“, der Bytes blind als float32/int16
//! interpretiert – der hat in der alten Version scheinbar gültige, aber falsche
//! Signale erzeugt.

pub mod excel;
pub mod imc;
pub mod tabular;
pub mod text;

use std::path::Path;

use anyhow::{Context, Result, bail};

use crate::data::{Dataset, RawTable};

/// Ergebnis eines Imports.
pub enum Loaded {
    /// Datei mit vollständiger Metainformation (IMC)
    Dataset(Dataset, Vec<imc::ChannelReport>),
    /// Tabelle – Zeitachse muss noch konfiguriert werden
    Table(RawTable),
}

pub fn load(path: &Path) -> Result<Loaded> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    if matches!(ext.as_str(), "xlsx" | "xlsm" | "xls" | "xlsb" | "ods") {
        return Ok(Loaded::Table(excel::read_excel(path)?));
    }

    let bytes = std::fs::read(path).with_context(|| format!("Datei '{}' kann nicht gelesen werden", path.display()))?;
    if imc::keys::looks_like_imc(&bytes) {
        let (mut ds, reports) = imc::read_bytes(&bytes).context("IMC-RAW-Datei konnte nicht gelesen werden")?;
        ds.source = path.to_path_buf();
        return Ok(Loaded::Dataset(ds, reports));
    }
    if is_probably_binary(&bytes) {
        bail!(
            "'{}' ist eine Binärdatei, aber keine IMC-RAW-Datei (beginnt nicht mit '|CF,').\n\
             Unbekannte Binärformate werden nicht geraten, um falsche Messwerte zu vermeiden.",
            path.display()
        );
    }
    let mut table = text::read_text(&bytes)?;
    table.source = path.to_path_buf();
    table.format = format!("Text ({})", ext.to_uppercase());
    Ok(Loaded::Table(table))
}

fn is_probably_binary(bytes: &[u8]) -> bool {
    let sample = &bytes[..bytes.len().min(8192)];
    if sample.is_empty() {
        return false;
    }
    let ctrl = sample.iter().filter(|&&b| b == 0 || (b < 0x09) || (0x0E..0x20).contains(&b)).count();
    ctrl * 100 / sample.len() > 2
}
