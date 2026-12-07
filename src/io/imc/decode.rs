//! Dekodierung der Binärdaten und Umrechnung in physikalische Werte.

use anyhow::{Context, Result, bail, ensure};

use super::model::*;

/// Liest die Rohwerte einer Komponente aus ihren Puffern (in Dateireihenfolge).
pub fn read_component_raw(buf: &[u8], file: &ImcFile, comp: &Component, warnings: &mut Vec<String>, channel: &str) -> Result<(Vec<f64>, NumberFormat)> {
    let cp = comp.cp.ok_or_else(|| {
        anyhow::anyhow!(tr_fmt!(
            "Kanal '{channel}': CP-Key (Zahlenformat) fehlt",
            "Channel '{channel}': missing CP key (numeric format)"
        ))
    })?;
    let fmt = NumberFormat::from_code(cp.number_format).ok_or_else(|| {
        anyhow::anyhow!(
            "{}",
            tr_fmt!(
                "Kanal '{channel}': Zahlenformat {} ({}) wird nicht unterstützt",
                "Channel '{channel}': numeric format {} ({}) is not supported",
                cp.number_format,
                NumberFormat::describe(cp.number_format)
            )
        )
    })?;
    ensure!(
        !comp.buffers.is_empty(),
        tr_fmt!(
            "Kanal '{channel}': Cb-Key (Pufferbeschreibung) fehlt",
            "Channel '{channel}': missing Cb key (buffer description)"
        )
    );

    let width = fmt.size();
    let elem_bytes = if cp.bytes == 0 { width } else { cp.bytes };
    if elem_bytes < width {
        bail!(tr_fmt!(
            "Kanal '{channel}': CP gibt {elem_bytes} Byte/Wert an, Format {fmt:?} braucht {width}",
            "Channel '{channel}': CP specifies {elem_bytes} bytes per sample, but {fmt:?} requires {width}"
        ));
    }
    if elem_bytes != width {
        warnings.push(tr_fmt!(
            "Kanal '{channel}': {elem_bytes} Byte je Wert gespeichert, Format {fmt:?} nutzt {width} – überzählige Bytes ignoriert",
            "Channel '{channel}': stored {elem_bytes} bytes per sample, but {fmt:?} uses {width}; extra bytes ignored"
        ));
    }
    let little_endian = file.processor != 2; // 1 = Intel; 2 = Motorola (Big-Endian)

    let multiplexed = cp.subsequent_samples > 1 || cp.distance_bytes > 0;
    let multiplexing = if multiplexed {
        warnings.push(tr_fmt!(
            "Kanal '{channel}': verschachtelte Speicherung (Folgewerte {}, Abstand {} Byte) – bitte Werte gegenprüfen",
            "Channel '{channel}': interleaved data ({} consecutive samples, {} byte stride); verify the values",
            cp.subsequent_samples,
            cp.distance_bytes
        ));
        let n_sub = usize::try_from(cp.subsequent_samples.max(1))?;
        let block_len = n_sub
            .checked_mul(elem_bytes)
            .context(tr!("CP: Blockgröße zu groß", "CP: block size is too large"))?;
        let dist = usize::try_from(cp.distance_bytes.max(0))?;
        let stride = if dist >= block_len {
            dist
        } else {
            block_len
                .checked_add(dist)
                .context(tr!("CP: Blockabstand zu groß", "CP: block stride is too large"))?
        };
        let offset = usize::try_from(cp.offset.max(0))?;
        Some((offset, block_len, stride))
    } else {
        None
    };

    let mut out = Vec::new();
    for b in &comp.buffers {
        let block = find_sample_block(file, b.sample_key_index).ok_or_else(|| {
            anyhow::anyhow!(
                "{}",
                tr_fmt!(
                    "Kanal '{channel}': CS-Key mit Index {} fehlt",
                    "Channel '{channel}': missing CS key with index {}",
                    b.sample_key_index
                )
            )
        })?;
        let available = buf
            .get(block.data_offset..)
            .and_then(|tail| tail.get(..block.data_len))
            .and_then(|samples| samples.get(b.offset_in_cs..))
            .with_context(|| {
                tr_fmt!(
                    "Kanal '{channel}': Pufferposition außerhalb des CS-Keys",
                    "Channel '{channel}': buffer offset outside the CS key"
                )
            })?;
        let size = b.size.min(available.len());
        if size < b.size {
            warnings.push(tr_fmt!(
                "Kanal '{channel}': Puffer ragt über das Ende des CS-Keys hinaus ({} statt {} Byte) – Datei unvollständig?",
                "Channel '{channel}': buffer extends beyond the CS key ({} instead of {} bytes); incomplete file?",
                size,
                b.size
            ));
        }
        let region = &available[..size];
        let filled = if b.filled_bytes > 0 && b.filled_bytes <= size { b.filled_bytes } else { size };

        // Ringpuffer: Daten beginnen bei offset_first_sample und laufen am Ende um
        let bytes: std::borrow::Cow<[u8]> = if b.offset_first_sample == 0 || size == 0 {
            std::borrow::Cow::Borrowed(&region[..filled])
        } else {
            let off = b.offset_first_sample % size;
            std::borrow::Cow::Owned((0..filled).map(|k| region[(off + k) % size]).collect())
        };

        if let Some((offset, block_len, stride)) = multiplexing {
            for block in bytes.get(offset..).unwrap_or_default().chunks(stride) {
                let samples = &block[..block.len().min(block_len)];
                out.extend(samples.chunks_exact(elem_bytes).map(|c| decode_value(&c[..width], fmt, little_endian)));
            }
        } else {
            if !bytes.len().is_multiple_of(elem_bytes) {
                warnings.push(tr_fmt!(
                    "Kanal '{channel}': Puffergröße {} ist kein Vielfaches von {elem_bytes} Byte – Rest ignoriert",
                    "Channel '{channel}': buffer size {} is not a multiple of {elem_bytes} bytes; trailing bytes ignored",
                    bytes.len()
                ));
            }
            out.extend(bytes.chunks_exact(elem_bytes).map(|c| decode_value(&c[..width], fmt, little_endian)));
        }
    }

    // Digitale Kanäle: optional einzelnes Bit über Maske extrahieren
    if (comp.digital || fmt == NumberFormat::Digital16) && cp.mask > 0 && cp.mask < (1 << 16) {
        let mask = cp.mask as u64;
        for v in &mut out {
            *v = if (*v as u64) & mask != 0 { 1.0 } else { 0.0 };
        }
    }
    Ok((out, fmt))
}

fn find_sample_block(file: &ImcFile, index: i64) -> Option<SampleBlock> {
    file.sample_blocks
        .iter()
        .find(|s| s.index == index)
        .or(if file.sample_blocks.len() == 1 { file.sample_blocks.first() } else { None })
        .copied()
}

fn decode_value(b: &[u8], fmt: NumberFormat, le: bool) -> f64 {
    macro_rules! rd {
        ($t:ty, $n:expr) => {{
            let mut a = [0u8; $n];
            a.copy_from_slice(&b[..$n]);
            if le { <$t>::from_le_bytes(a) as f64 } else { <$t>::from_be_bytes(a) as f64 }
        }};
    }
    match fmt {
        NumberFormat::U8 => b[0] as f64,
        NumberFormat::I8 => b[0] as i8 as f64,
        NumberFormat::U16 | NumberFormat::Digital16 => rd!(u16, 2),
        NumberFormat::I16 => rd!(i16, 2),
        NumberFormat::U32 => rd!(u32, 4),
        NumberFormat::I32 => rd!(i32, 4),
        NumberFormat::F32 => rd!(f32, 4),
        NumberFormat::F64 => rd!(f64, 8),
        NumberFormat::U48 => {
            let mut v: u64 = 0;
            for i in 0..6 {
                let byte = if le { b[i] } else { b[5 - i] };
                v |= (byte as u64) << (8 * i);
            }
            v as f64
        }
    }
}

/// Wendet Faktor und Offset aus dem CR-Key an: `physikalisch = roh * Faktor + Offset`.
///
/// Nach Spezifikation gilt die Skalierung, wenn das Transformations-Flag gesetzt ist.
/// Ganzzahlige Rohwerte (ADC-Counts) werden zusätzlich immer skaliert, da sie ohne
/// Faktor keine physikalische Bedeutung haben. Genau diese Skalierung fehlte im alten
/// Binär-Fallback – dort standen Rohwerte statt Volt im Ergebnis.
pub fn apply_scaling(values: &mut [f64], cr: Option<&CrInfo>, fmt: NumberFormat, warnings: &mut Vec<String>, channel: &str) -> (f64, f64, bool) {
    let Some(cr) = cr else {
        if fmt.is_integer() {
            warnings.push(tr_fmt!(
                "Kanal '{channel}': ganzzahlige Rohwerte ohne CR-Key (Skalierung) – Werte sind ADC-Counts",
                "Channel '{channel}': raw integers without a CR key (scaling); values are ADC counts"
            ));
        }
        return (1.0, 0.0, false);
    };
    let factor = if cr.factor == 0.0 { 1.0 } else { cr.factor };
    let trivial = factor == 1.0 && cr.offset == 0.0;
    let apply = !trivial && (cr.transform || fmt.is_integer());
    if apply {
        for v in values.iter_mut() {
            *v = *v * factor + cr.offset;
        }
    } else if !trivial {
        warnings.push(tr_fmt!(
            "Kanal '{channel}': CR enthält Faktor {factor} / Offset {} bei Gleitkommadaten ohne Transformations-Flag – nicht angewendet",
            "Channel '{channel}': CR provides scale factor {factor} / offset {} for floating-point data without the transformation flag; scaling not applied",
            cr.offset
        ));
    }
    (factor, cr.offset, apply)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_formats() {
        assert_eq!(decode_value(&(-2i16).to_le_bytes(), NumberFormat::I16, true), -2.0);
        assert_eq!(decode_value(&1.5f32.to_le_bytes(), NumberFormat::F32, true), 1.5);
        assert_eq!(decode_value(&[1, 0, 0, 0, 0, 1], NumberFormat::U48, true), (1u64 + (1u64 << 40)) as f64);
        assert_eq!(decode_value(&300u16.to_be_bytes(), NumberFormat::U16, false), 300.0);
    }
}
