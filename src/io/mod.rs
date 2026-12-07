//! Datei-Import.
//!
//! Die Erkennung erfolgt am **Inhalt**, nicht an der Endung: Eine `.raw`/`.dat`-Datei,
//! die mit `|CF,` beginnt, ist eine IMC-Datei und wird ausschließlich vom IMC-Parser
//! gelesen. Es gibt bewusst keinen „Binär-Fallback“, der Bytes blind als float32/int16
//! interpretiert – der hat in der alten Version scheinbar gültige, aber falsche
//! Signale erzeugt.

pub mod excel;
pub mod export;
pub mod hdf5;
pub mod imc;
pub mod imc3;
pub mod parquet;
pub mod raw_export;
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

    if matches!(ext.as_str(), "h5" | "hdf5" | "hdf") {
        return Ok(Loaded::Dataset(hdf5::read_file(path)?, Vec::new()));
    }
    if ext == "parquet" {
        return Ok(Loaded::Dataset(parquet::read_file(path)?, Vec::new()));
    }
    if ext == "json" {
        return Ok(Loaded::Dataset(export::read_json(path)?, Vec::new()));
    }
    let bytes = std::fs::read(path).with_context(|| tr_fmt!("Datei '{}' kann nicht gelesen werden", "Could not read file '{}'", path.display()))?;
    if bytes.starts_with(b"PAR1") {
        return Ok(Loaded::Dataset(parquet::read_file(path)?, Vec::new()));
    }
    if bytes.starts_with(b"\x89HDF\r\n\x1a\n") {
        return Ok(Loaded::Dataset(hdf5::read_file(path)?, Vec::new()));
    }
    if imc3::looks_like_imc3(&bytes) {
        let (mut ds, reports) = imc3::read_bytes(&bytes).context("IMC3 import failed")?;
        ds.source = path.to_path_buf();
        if ds.channels.len() == 1 && (ds.channels[0].name.is_empty() || ds.channels[0].name == "channel") {
            ds.channels[0].name = path.file_stem().unwrap_or_default().to_string_lossy().to_string();
        }
        export::validate_dataset(&ds)?;
        return Ok(Loaded::Dataset(ds, reports));
    }
    if imc::keys::looks_like_imc(&bytes) {
        let (mut ds, reports) = imc::read_bytes(&bytes).context(tr!("IMC-RAW-Datei konnte nicht gelesen werden", "Could not read the IMC RAW file"))?;
        ds.source = path.to_path_buf();
        return Ok(Loaded::Dataset(ds, reports));
    }
    if is_probably_binary(&bytes) {
        bail!(
            "{}",
            tr_fmt!(
                "'{}' ist eine Binärdatei, aber keine IMC-RAW-Datei (beginnt nicht mit '|CF,').\n\
                 Unbekannte Binärformate werden nicht geraten, um falsche Messwerte zu vermeiden.",
                "'{}' is a binary file but not an IMC RAW file (it does not start with '|CF,').\n\
                 The application does not guess unknown binary formats, to avoid producing incorrect measurement values.",
                path.display()
            )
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
