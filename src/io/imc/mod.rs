//! Eigener Leser für IMC-RAW-Dateien (imc FAMOS-Format).
//!
//! Ablauf: [`keys`] zerlegt die Datei, [`parse`] baut die Kanalstruktur auf,
//! [`decode`] liest Binärwerte und skaliert sie physikalisch; hier wird daraus ein
//! [`Dataset`] mit **Zeitachse in Sekunden** (Einheit aus dem CD-Key umgerechnet).

pub mod decode;
pub mod fields;
pub mod keys;
pub mod model;
pub mod parse;
#[doc(hidden)]
pub mod writer;

use std::path::Path;

use anyhow::{Context, Result};

use crate::data::{Channel, Dataset, XAxis, units};
use model::*;

/// Detailinformation je Kanal (für Diagnose/Anzeige).
#[derive(Clone, Debug)]
pub struct ChannelReport {
    pub name: String,
    pub unit: String,
    pub samples: usize,
    pub number_format: String,
    pub factor: f64,
    pub offset: f64,
    pub scaled: bool,
    pub dx_file: f64,
    pub x_unit_file: String,
    pub sample_rate_hz: Option<f64>,
    pub x0_seconds: f64,
}

pub fn read_file(path: &Path) -> Result<(Dataset, Vec<ChannelReport>)> {
    let buf = std::fs::read(path).with_context(|| tr_fmt!("Datei '{}' kann nicht gelesen werden", "Could not read file '{}'", path.display()))?;
    let (mut ds, reports) = read_bytes(&buf)?;
    ds.source = path.to_path_buf();
    Ok((ds, reports))
}

pub fn read_bytes(buf: &[u8]) -> Result<(Dataset, Vec<ChannelReport>)> {
    let file = parse::parse_structure(buf)?;
    let mut warnings = file.warnings.clone();
    let mut ds = Dataset {
        format: "IMC RAW".into(),
        ..Default::default()
    };
    let mut reports = Vec::new();
    if file.processor == 2 {
        warnings.push(
            tr!(
                "Datei im Big-Endian-Format (Motorola) – Werte werden entsprechend gelesen",
                "The file uses big-endian (Motorola) byte order; samples are read accordingly"
            )
            .into(),
        );
    }

    for (gi, g) in file.groups.iter().enumerate() {
        let name = unique_name(
            &ds,
            if g.name.trim().is_empty() {
                tr_fmt!("Kanal {}", "Channel {}", gi + 1)
            } else {
                g.name.trim().to_string()
            },
        );
        match build_channel(buf, &file, g, &name, &mut warnings) {
            Ok((ch, rep)) => {
                ds.notes.push(describe_channel(&rep));
                ds.channels.push(ch);
                reports.push(rep);
            }
            Err(e) => warnings.push(tr_fmt!("Kanal '{name}' übersprungen: {e:#}", "Channel '{name}' skipped: {e:#}")),
        }
    }
    anyhow::ensure!(
        !ds.channels.is_empty(),
        "{}",
        tr_fmt!("Keine Kanäle lesbar:\n{}", "No readable channels:\n{}", warnings.join("\n"))
    );
    ds.trigger_time = file.groups.iter().find_map(|g| g.trigger).or(file.global_trigger).map(|t| t.to_string());
    ds.notes.extend(warnings);
    Ok((ds, reports))
}

fn build_channel(buf: &[u8], file: &ImcFile, g: &ChannelGroup, name: &str, warnings: &mut Vec<String>) -> Result<(Channel, ChannelReport)> {
    let ycomp = g
        .components
        .iter()
        .find(|c| c.index == 1)
        .or(g.components.first())
        .ok_or_else(|| anyhow::anyhow!("keine Komponente (CC) vorhanden"))?;
    let (mut values, fmt) = decode::read_component_raw(buf, file, ycomp, warnings, name)?;
    let (factor, offset, scaled) = decode::apply_scaling(&mut values, ycomp.cr.as_ref(), fmt, warnings, name);
    let unit = ycomp.cr.as_ref().map(|c| c.unit.trim().to_string()).unwrap_or_default();

    // --- Abszisse ---------------------------------------------------------------
    let xcomp = g.components.iter().find(|c| c.index == 2);
    let (x, x_is_time, x_unit, source_x_unit, dx_file) = if let Some(xc) = xcomp {
        // XY-Daten: X-Werte aus Komponente 2 (mit eigener Skalierung und Einheit)
        let (mut xv, xfmt) = decode::read_component_raw(buf, file, xc, warnings, name)?;
        decode::apply_scaling(&mut xv, xc.cr.as_ref(), xfmt, warnings, name);
        let xu = xc.cr.as_ref().map(|c| c.unit.trim().to_string()).unwrap_or_default();
        anyhow::ensure!(xv.len() == values.len(), "XY-Kanal: Anzahl X ({}) ≠ Anzahl Y ({})", xv.len(), values.len());
        match units::time_unit_to_seconds(&xu) {
            Some(f) => {
                xv.iter_mut().for_each(|v| *v *= f);
                (XAxis::Explicit(xv), true, "s".to_string(), xu, f64::NAN)
            }
            None => (XAxis::Explicit(xv), false, xu.clone(), xu, f64::NAN),
        }
    } else {
        let cd = g.cd.as_ref();
        let dx = cd.map(|c| c.dx).unwrap_or(0.0);
        let unit_file = cd.map(|c| c.unit.trim().to_string()).unwrap_or_default();
        let x0_file = ycomp.buffers.first().map(|b| b.x0).or(cd.and_then(|c| c.x0)).unwrap_or(0.0);
        if cd.is_none() {
            warnings.push(tr_fmt!(
                "Kanal '{name}': kein CD-Key – Abtastrate unbekannt, bitte manuell setzen",
                "Channel '{name}': no CD key; set the unknown sample rate manually"
            ));
        }
        if dx <= 0.0 {
            warnings.push(tr_fmt!(
                "Kanal '{name}': ungültiges Abtastintervall dx = {dx} – bitte Abtastrate manuell setzen",
                "Channel '{name}': invalid sampling interval dx = {dx}; set the sample rate manually"
            ));
        }
        match units::time_unit_to_seconds(&unit_file) {
            Some(f) if dx > 0.0 => (XAxis::Uniform { dx: dx * f, x0: x0_file * f }, true, "s".to_string(), unit_file, dx),
            Some(_) | None if dx > 0.0 && unit_file.is_empty() => {
                warnings.push(tr_fmt!(
                    "Kanal '{name}': Zeiteinheit fehlt im CD-Key – Sekunden angenommen (dx = {dx})",
                    "Channel '{name}': no time unit in the CD key; seconds assumed (dx = {dx})"
                ));
                (XAxis::Uniform { dx, x0: x0_file }, true, "s".to_string(), String::new(), dx)
            }
            _ => (
                XAxis::Uniform {
                    dx: if dx > 0.0 { dx } else { 1.0 },
                    x0: x0_file,
                },
                false,
                unit_file.clone(),
                unit_file,
                dx,
            ),
        }
    };

    if g.components.len() > 2 || g.cg.map(|c| c.field_type >= 4).unwrap_or(false) {
        warnings.push(tr_fmt!(
            "Kanal '{name}': komplexe/mehrkomponentige Daten – nur Komponente 1 (Realteil/Betrag) gelesen",
            "Channel '{name}': complex or multicomponent data; only component 1 (real part/magnitude) was read"
        ));
    }

    let ch = Channel {
        name: name.to_string(),
        unit: unit.clone(),
        comment: g.comment.clone(),
        values,
        x,
        x_is_time,
        x_unit,
        source_x_unit: source_x_unit.clone(),
    };
    let rep = ChannelReport {
        name: name.to_string(),
        unit,
        samples: ch.len(),
        number_format: NumberFormat::describe(ycomp.cp.map(|c| c.number_format).unwrap_or(0)).to_string(),
        factor,
        offset,
        scaled,
        dx_file,
        x_unit_file: source_x_unit,
        sample_rate_hz: ch.sample_rate(),
        x0_seconds: ch.x_at(0),
    };
    Ok((ch, rep))
}

fn describe_channel(r: &ChannelReport) -> String {
    let fs = r.sample_rate_hz.map(|f| format!("{f:.6} Hz")).unwrap_or_else(|| "unbekannt".into());
    tr_fmt!(
        "Kanal '{}': {} Werte ({}), Einheit '{}', dx = {} {} → Abtastrate {fs}{}",
        "Channel '{}': {} samples ({}), unit '{}', dx = {} {} → sample rate {fs}{}",
        r.name,
        r.samples,
        r.number_format,
        r.unit,
        r.dx_file,
        r.x_unit_file,
        if r.scaled {
            format!(", skaliert mit Faktor {} / Offset {}", r.factor, r.offset)
        } else {
            String::new()
        }
    )
}

fn unique_name(ds: &Dataset, base: String) -> String {
    if ds.find(&base).is_none() {
        return base;
    }
    (2..).map(|i| format!("{base} ({i})")).find(|n| ds.find(n).is_none()).unwrap()
}

#[cfg(test)]
mod tests {
    use super::writer::*;
    use super::*;

    #[test]
    fn int16_ms_channel_is_scaled_and_timed_correctly() {
        // 4 Werte int16, Faktor 0.001 V/Count, Offset 0.5 V, dx = 0.1 ms → 10 kHz
        let raw: Vec<i16> = vec![0, 1000, -1000, 2000];
        let file = ImcBuilder::new()
            .channel(TestChannel {
                name: "xl".into(),
                unit: "V".into(),
                dx: 0.1,
                x_unit: "ms".into(),
                data: TestData::I16(raw),
                factor: 0.001,
                offset: 0.5,
                transform: true,
                ..Default::default()
            })
            .build();
        let (ds, rep) = read_bytes(&file).unwrap();
        let ch = &ds.channels[0];
        assert_eq!(ch.name, "xl");
        assert_eq!(ch.unit, "V");
        assert_eq!(ch.values, vec![0.5, 1.5, -0.5, 2.5]);
        let fs = ch.sample_rate().unwrap();
        assert!((fs - 10_000.0).abs() < 1e-6, "fs = {fs}");
        assert!(rep[0].scaled);
    }

    #[test]
    fn two_float_channels_share_one_cs_and_names_with_comma_and_umlaut() {
        let file = ImcBuilder::new()
            .channel(TestChannel {
                name: "Druck, vorne (ü)".into(),
                unit: "mbar".into(),
                dx: 0.005,
                x_unit: "s".into(),
                data: TestData::F32(vec![1.0, 2.0, 3.0]),
                ..Default::default()
            })
            .channel(TestChannel {
                name: "yr".into(),
                unit: "V".into(),
                dx: 0.005,
                x_unit: "s".into(),
                data: TestData::F64(vec![-1.0, -2.0]),
                ..Default::default()
            })
            .build();
        let (ds, _) = read_bytes(&file).unwrap();
        assert_eq!(ds.channels.len(), 2);
        assert_eq!(ds.channels[0].name, "Druck, vorne (ü)");
        assert_eq!(ds.channels[0].values, vec![1.0, 2.0, 3.0]);
        assert_eq!(ds.channels[1].values, vec![-1.0, -2.0]);
        assert!((ds.channels[1].sample_rate().unwrap() - 200.0).abs() < 1e-9);
    }

    #[test]
    fn ring_buffer_start_offset() {
        let file = ImcBuilder::new()
            .channel(TestChannel {
                name: "r".into(),
                dx: 1.0,
                x_unit: "s".into(),
                data: TestData::I16(vec![30, 40, 10, 20]),
                ring_offset_bytes: 4, // ältester Wert steht an Position 2
                ..Default::default()
            })
            .build();
        let (ds, _) = read_bytes(&file).unwrap();
        assert_eq!(ds.channels[0].values, vec![10.0, 20.0, 30.0, 40.0]);
    }

    #[test]
    fn binary_payload_with_separators_is_not_misparsed() {
        // Werte, deren Bytes '|' (0x7C) und ';' (0x3B) enthalten
        let v = vec![i16::from_le_bytes([0x7C, 0x3B]), i16::from_le_bytes([0x2C, 0x7C])];
        let file = ImcBuilder::new()
            .channel(TestChannel {
                name: "b".into(),
                dx: 1.0,
                x_unit: "s".into(),
                data: TestData::I16(v.clone()),
                ..Default::default()
            })
            .build();
        let (ds, _) = read_bytes(&file).unwrap();
        assert_eq!(ds.channels[0].values, v.iter().map(|&x| x as f64).collect::<Vec<_>>());
    }

    #[test]
    fn xy_channel_uses_component_two_as_time() {
        let file = ImcBuilder::new()
            .channel(TestChannel {
                name: "xy".into(),
                data: TestData::F32(vec![5.0, 6.0, 7.0]),
                x_data: Some((vec![0.0, 2.0, 4.0], "ms".into())),
                ..Default::default()
            })
            .build();
        let (ds, _) = read_bytes(&file).unwrap();
        let ch = &ds.channels[0];
        assert_eq!(ch.x_values(), vec![0.0, 0.002, 0.004]);
        assert!((ch.sample_rate().unwrap() - 500.0).abs() < 1e-9);
    }
}
