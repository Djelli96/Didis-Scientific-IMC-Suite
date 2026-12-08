//! Bounded reader for structured IMC3 files and the previously supported
//! single-channel subset. Binary sample payloads are never searched for keys
//! when their lengths are known.

mod structured;

use super::imc::ChannelReport;
use crate::data::{Channel, Dataset, XAxis, units};
use anyhow::{Context, Result, bail, ensure};
use serde::Serialize;
use std::path::Path;

const HEADER: &[u8] = b"|imc3,1;";

pub fn looks_like_imc3(bytes: &[u8]) -> bool {
    bytes.starts_with(HEADER)
}

pub(super) fn looks_like_structured(bytes: &[u8]) -> bool {
    looks_like_imc3(bytes) && bytes[HEADER.len()..].starts_with(b"|CB1")
}

/// Channel summary computed from the structured file's descriptors and index.
/// Explicit X coordinates and their sample rate are unknown without sample I/O.
#[derive(Clone, Debug, Serialize)]
pub struct ChannelPreview {
    pub id: u32,
    pub name: String,
    pub unit: String,
    pub samples: usize,
    pub x_unit: String,
    pub x_is_time: bool,
    pub x_start: Option<f64>,
    pub x_end: Option<f64>,
    pub sample_rate_hz: Option<f64>,
    pub trigger_time: Option<String>,
}

/// Inspect structured IMC3 channel metadata without reading sample payloads.
pub fn preview_file(path: &Path) -> Result<Vec<ChannelPreview>> {
    structured::preview_file(path)
}

/// Load exact channel names from a structured IMC3 file without decoding other
/// channels. Empty names select all channels. The optional time window is
/// inclusive, in physical seconds, and requires time-axis channels.
pub fn read_selected_file(path: &Path, names: &[String], time_window_s: Option<(f64, f64)>) -> Result<(Dataset, Vec<ChannelReport>)> {
    structured::read_file(path, names, time_window_s)
}

struct Block<'a> {
    marker: &'a [u8],
    bytes: &'a [u8],
    offset: usize,
}

fn is_marker(bytes: &[u8], pos: usize) -> bool {
    bytes
        .get(pos..pos.saturating_add(4))
        .is_some_and(|b| b[0] == b'|' && b[1].is_ascii_uppercase() && b[2].is_ascii_uppercase() && b[3].is_ascii_digit())
}

fn next_marker(bytes: &[u8], start: usize) -> usize {
    (start..bytes.len()).find(|&p| is_marker(bytes, p)).unwrap_or(bytes.len())
}

fn u16_at(b: &[u8], p: usize) -> Result<u16> {
    Ok(u16::from_le_bytes(b.get(p..p + 2).context("Truncated IMC3 uint16 field")?.try_into()?))
}
fn u32_at(b: &[u8], p: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(b.get(p..p + 4).context("Truncated IMC3 uint32 field")?.try_into()?))
}
fn f64_at(b: &[u8], p: usize) -> Result<f64> {
    Ok(f64::from_le_bytes(b.get(p..p + 8).context("Truncated IMC3 float64 field")?.try_into()?))
}

fn blocks(bytes: &[u8]) -> Result<Vec<Block<'_>>> {
    ensure!(looks_like_imc3(bytes), "Unsupported IMC3 header (expected |imc3,1;)");
    let mut result = Vec::new();
    let mut pos = next_marker(bytes, HEADER.len());
    while pos < bytes.len() {
        let marker = &bytes[pos..pos + 4];
        let rest = &bytes[pos..];
        let end = match marker {
            b"|RC5" => {
                let count = u32_at(rest, 12).context("Truncated IMC3 RC5 header")? as usize;
                let end = pos.checked_add(16).and_then(|p| p.checked_add(count)).context("IMC3 RC5 length overflow")?;
                ensure!(
                    end <= bytes.len(),
                    "Truncated IMC3 RC5 payload: declared {count} bytes, only {} available",
                    rest.len().saturating_sub(16)
                );
                ensure!(
                    end == bytes.len() || is_marker(bytes, end) || bytes[end..].iter().all(u8::is_ascii_whitespace),
                    "IMC3 RC5 payload length does not end at a block boundary"
                );
                end
            }
            // RN1 has no verified length field. The supported layout is one
            // terminal data block. Reject apparent later metadata instead of
            // turning an additional channel header into float samples.
            b"|RN1" => {
                let payload = &rest[4..];
                ensure!(
                    !(0..payload.len()).any(|pos| is_marker(payload, pos)),
                    "Ambiguous IMC3 RN1 payload: terminal single-channel layout required; a later block marker was found"
                );
                bytes.len()
            }
            b"|CM1" => {
                let n = u16_at(rest, 24).context("Truncated IMC3 CM1 unit field")? as usize;
                ensure!(26 + n <= rest.len(), "Truncated IMC3 CM1 unit string");
                next_marker(bytes, pos + 26 + n)
            }
            b"|CC1" | b"|CC2" | b"|CC3" | b"|RT1" => {
                ensure!(rest.len() >= 24, "Truncated IMC3 {} metadata", String::from_utf8_lossy(marker));
                next_marker(bytes, pos + 24)
            }
            _ => next_marker(bytes, pos + 4),
        };
        result.push(Block {
            marker,
            bytes: &bytes[pos..end],
            offset: pos,
        });
        pos = if end < bytes.len() && is_marker(bytes, end) {
            end
        } else {
            next_marker(bytes, end)
        };
    }
    Ok(result)
}

fn text(bytes: &[u8]) -> String {
    let decoded = match std::str::from_utf8(bytes) {
        Ok(decoded) => std::borrow::Cow::Borrowed(decoded),
        Err(_) => encoding_rs::WINDOWS_1252.decode(bytes).0,
    };
    decoded
        .trim_matches(|c: char| c == '\0' || c.is_whitespace() || c == ';' || c == ',')
        .to_string()
}

fn name(block: Option<&Block<'_>>) -> String {
    let Some(block) = block else { return String::new() };
    // The reference layout does not define a name-length field. Retain the
    // longest printable run, with a filename fallback supplied by io::load.
    block.bytes[4..]
        .split(|b| *b < 0x20 || *b == 0x7f)
        .max_by_key(|s| s.len())
        .map(text)
        .unwrap_or_default()
}

fn axis(block: Option<&Block<'_>>, label: &str, ch: &mut Channel) -> Result<(f64, f64, String)> {
    let Some(block) = block else {
        return Ok((1.0, 0.0, if label == "X" { "index".into() } else { String::new() }));
    };
    let delta = f64_at(block.bytes, 8)?;
    let origin = f64_at(block.bytes, 16)?;
    ensure!(
        delta.is_finite() && delta != 0.0 && origin.is_finite(),
        "Invalid IMC3 {label}-axis scale or origin"
    );
    let unit = block.bytes[24..]
        .split(|b| *b < 0x20 || *b == 0x7f)
        .filter(|s| !s.is_empty())
        .next_back()
        .map(text)
        .unwrap_or_default();
    ch.metadata.properties.insert(format!("{label}delta"), delta.to_string());
    ch.metadata.properties.insert(format!("{label}offset"), origin.to_string());
    ch.metadata.properties.insert(format!("{label}unit"), unit.clone());
    Ok((delta, origin, unit))
}

pub fn read_bytes(bytes: &[u8]) -> Result<(Dataset, Vec<ChannelReport>)> {
    if looks_like_structured(bytes) {
        return structured::read(bytes);
    }
    read_legacy(bytes)
}

/// Return each recognized block's name, file byte offset and full span.
pub fn inspect_blocks(bytes: &[u8]) -> Result<Vec<(String, usize, usize)>> {
    if looks_like_structured(bytes) {
        return structured::inspect(bytes);
    }
    Ok(blocks(bytes)?
        .into_iter()
        .map(|block| (String::from_utf8_lossy(&block.marker[1..]).into_owned(), block.offset, block.bytes.len()))
        .collect())
}

fn read_legacy(bytes: &[u8]) -> Result<(Dataset, Vec<ChannelReport>)> {
    let blocks = blocks(bytes)?;
    let first = |m: &[u8]| blocks.iter().find(|b| b.marker == m);
    ensure!(
        blocks.iter().filter(|b| b.marker == b"|CN1").count() <= 1 && blocks.iter().filter(|b| b.marker == b"|CM1").count() == 1,
        "IMC3 requires exactly one CM1 channel description; multiple-channel layout is not verified"
    );
    for marker in [b"|CC1", b"|CC2", b"|CC3", b"|RT1"] {
        ensure!(
            blocks.iter().filter(|b| b.marker == marker).count() <= 1,
            "Multiple IMC3 {} blocks are not supported",
            String::from_utf8_lossy(marker)
        );
    }
    let cm = first(b"|CM1").context("IMC3 CM1 scale/type metadata is missing")?;
    let value_type = u32_at(cm.bytes, 4)?;
    ensure!(
        value_type == 7,
        "Unsupported IMC3 CM1 value type {value_type}; only verified type 7 (float32 little endian) is supported"
    );
    let scale = f64_at(cm.bytes, 8)?;
    let offset = f64_at(cm.bytes, 16)?;
    ensure!(scale.is_finite() && offset.is_finite(), "Invalid IMC3 raw scale or offset");
    let unit_len = u16_at(cm.bytes, 24)? as usize;
    let unit = text(cm.bytes.get(26..26 + unit_len).context("Truncated IMC3 CM1 unit")?);
    let mut ch = Channel {
        name: name(first(b"|CN1")),
        unit,
        comment: String::new(),
        values: Vec::new(),
        x: XAxis::Uniform { dx: 1.0, x0: 0.0 },
        x_is_time: false,
        x_unit: String::new(),
        source_x_unit: String::new(),
        metadata: Default::default(),
    };
    ch.metadata.properties.insert("raw_scale".into(), scale.to_string());
    ch.metadata.properties.insert("raw_offset".into(), offset.to_string());
    ch.metadata.properties.insert("imc3_value_type".into(), value_type.to_string());
    let (dx, mut x0, x_unit) = axis(first(b"|CC1"), "X", &mut ch)?;
    let (_, _, y_unit) = axis(first(b"|CC2"), "Y", &mut ch)?;
    axis(first(b"|CC3"), "Z", &mut ch)?;
    if ch.unit.is_empty() {
        ch.unit = y_unit;
    }
    if let Some(rt) = first(b"|RT1") {
        x0 = f64_at(rt.bytes, 16)?;
        ensure!(x0.is_finite(), "Invalid IMC3 RT1 X offset");
        ch.metadata.properties.insert("Xoffset".into(), x0.to_string());
    }
    let rc = blocks.iter().any(|b| b.marker == b"|RC5" && b.bytes.len() > 16);
    let rn = blocks.iter().any(|b| b.marker == b"|RN1");
    ensure!(!(rc && rn), "IMC3 mixed RC5/RN1 payloads are not a verified layout");
    for block in blocks.iter().filter(|b| (b.marker == b"|RC5" && b.bytes.len() > 16) || b.marker == b"|RN1") {
        let payload = &block.bytes[if block.marker == b"|RC5" { 16 } else { 4 }..];
        ensure!(
            payload.len() % 4 == 0,
            "IMC3 sample payload has {} bytes, not a multiple of float32 size",
            payload.len()
        );
        ch.values.extend(
            payload
                .chunks_exact(4)
                .map(|p| f32::from_le_bytes(p.try_into().expect("four-byte chunk")) as f64 * scale + offset),
        );
    }
    ensure!(!ch.values.is_empty(), "IMC3 contains no usable sample payload");
    let time_scale = units::time_unit_to_seconds(&x_unit);
    ensure!(time_scale.is_none() || dx > 0.0, "IMC3 time-axis interval must be positive");
    ch.x_is_time = time_scale.is_some();
    ch.x_unit = if ch.x_is_time { "s".into() } else { x_unit.clone() };
    ch.source_x_unit = x_unit.clone();
    let f = time_scale.unwrap_or(1.0);
    ensure!((dx * f).is_finite() && (x0 * f).is_finite(), "IMC3 X-axis conversion overflow");
    ch.x = XAxis::Uniform { dx: dx * f, x0: x0 * f };
    let report = ChannelReport {
        name: ch.name.clone(),
        unit: ch.unit.clone(),
        samples: ch.len(),
        number_format: "IMC3 float32 little endian (CM1 type 7)".into(),
        factor: scale,
        offset,
        scaled: scale != 1.0 || offset != 0.0,
        dx_file: dx,
        x_unit_file: x_unit,
        sample_rate_hz: ch.sample_rate(),
        x0_seconds: ch.x_at(0),
    };
    let mut ds = Dataset {
        format: "IMC3".into(),
        channels: vec![ch],
        ..Default::default()
    };
    if first(b"|CC1").is_none() {
        ds.warn_import(
            tr!(
                "IMC3: keine X-Achsen-Metadaten; Stichprobenindex wird verwendet (Abtastrate unbekannt).",
                "IMC3: no X-axis metadata; sample index is used (sampling frequency unknown)."
            )
            .into(),
        );
    }
    if !rc && !rn {
        bail!("IMC3 has neither RC5 nor RN1 sample data");
    }
    Ok((ds, vec![report]))
}
