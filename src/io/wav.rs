//! RIFF/WAVE PCM and IEEE float import. Values are relative to digital full scale,
//! not calibrated pressure, voltage or any other physical quantity.

use anyhow::{Context, Result, bail, ensure};

use crate::data::{Channel, ChannelMetadata, Dataset, XAxis};

const GUID_TAIL: [u8; 12] = [0, 0, 0x10, 0, 0x80, 0, 0, 0xaa, 0, 0x38, 0x9b, 0x71];

#[derive(Clone, Copy)]
enum Encoding {
    Pcm,
    Float,
}

struct Format {
    encoding: Encoding,
    rate: u32,
    channels: usize,
    frame_bytes: usize,
    bits: u16,
    valid_bits: u16,
    channel_mask: Option<u32>,
}

impl Format {
    fn parse(bytes: &[u8]) -> Result<Self> {
        ensure!(bytes.len() >= 16, "Truncated WAVE fmt chunk");
        let mut tag = u32::from(u16_le(bytes, 0));
        let channels = usize::from(u16_le(bytes, 2));
        let rate = u32_le(bytes, 4);
        let byte_rate = u32_le(bytes, 8);
        let frame_bytes = usize::from(u16_le(bytes, 12));
        let bits = u16_le(bytes, 14);
        let (valid_bits, channel_mask) = if tag == 0xfffe {
            ensure!(bytes.len() >= 40, "Truncated WAVEFORMATEXTENSIBLE descriptor");
            let extension_size = usize::from(u16_le(bytes, 16));
            ensure!(extension_size >= 22 && bytes.len() >= 18 + extension_size, "Invalid WAVEFORMATEXTENSIBLE size");
            ensure!(bytes[28..40] == GUID_TAIL, "Unsupported WAVEFORMATEXTENSIBLE subtype");
            tag = u32_le(bytes, 24);
            (u16_le(bytes, 18), Some(u32_le(bytes, 20)))
        } else {
            (bits, None)
        };
        let encoding = match (tag, bits) {
            (1, 8 | 16 | 24 | 32) => Encoding::Pcm,
            (3, 32 | 64) if valid_bits == bits => Encoding::Float,
            _ => bail!("Unsupported WAVE encoding {tag} with {bits} bits; only PCM and IEEE float are supported"),
        };
        ensure!(rate > 0 && channels > 0, "Invalid WAVE sample rate or channel count");
        ensure!(valid_bits > 0 && valid_bits <= bits, "Invalid WAVE sample precision");
        ensure!(frame_bytes == channels * usize::from(bits / 8), "Invalid WAVE frame alignment");
        ensure!(u64::from(byte_rate) == u64::from(rate) * frame_bytes as u64, "Invalid WAVE byte rate");
        Ok(Self {
            encoding,
            rate,
            channels,
            frame_bytes,
            bits,
            valid_bits,
            channel_mask,
        })
    }

    fn sample(&self, bytes: &[u8]) -> Result<f64> {
        if matches!(self.encoding, Encoding::Float) {
            return Ok(if self.bits == 32 {
                f32::from_le_bytes(bytes.try_into().expect("checked float32 width")) as f64
            } else {
                f64::from_le_bytes(bytes.try_into().expect("checked float64 width"))
            });
        }
        let raw = match self.bits {
            8 => i32::from(bytes[0]) - 128, // 8-bit PCM encodes silence as 128.
            16 => i32::from(i16::from_le_bytes(bytes.try_into().expect("checked PCM16 width"))),
            24 => {
                let sign = if bytes[2] & 0x80 == 0 { 0 } else { 0xff };
                i32::from_le_bytes([bytes[0], bytes[1], bytes[2], sign])
            }
            32 => i32::from_le_bytes(bytes.try_into().expect("checked PCM32 width")),
            _ => unreachable!("checked PCM width"),
        };
        let padding = (1_i64 << (self.bits - self.valid_bits)) - 1;
        ensure!(i64::from(raw) & padding == 0, "WAVE PCM sample has nonzero padding bits");
        let full_scale = 1_i64 << (self.bits - 1);
        Ok(f64::from(raw) / full_scale as f64)
    }
}

fn u16_le(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes(bytes[offset..offset + 2].try_into().expect("checked WAVE field"))
}

fn u32_le(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().expect("checked WAVE field"))
}

pub(crate) fn looks_like(bytes: &[u8]) -> bool {
    bytes.get(8..12) == Some(b"WAVE") && matches!(bytes.get(..4), Some(b"RIFF" | b"RIFX" | b"RF64" | b"BW64"))
}

pub(crate) fn read_bytes(bytes: &[u8]) -> Result<Dataset> {
    ensure!(looks_like(bytes), "Missing RIFF/WAVE header");
    ensure!(bytes.starts_with(b"RIFF"), "Only little-endian RIFF/WAVE is supported (not RIFX, RF64 or BW64)");
    let riff_size = u32_le(bytes, 4);
    let declared_end = match riff_size {
        0 | u32::MAX => bytes.len(),
        size => (size as usize)
            .checked_add(8)
            .context(tr!("WAVE-RIFF-Größe zu groß", "WAVE RIFF size overflow"))?,
    };
    ensure!(
        (12..=bytes.len().saturating_add(1)).contains(&declared_end),
        tr!("WAVE-RIFF-Größe passt nicht zur Dateigröße", "WAVE RIFF length does not match file size")
    );
    let riff_end = declared_end.min(bytes.len());
    let trailing_bytes = bytes.len() - riff_end;
    let mut skipped_final_padding = false;

    let mut format = None;
    let mut data = None;
    let mut remaining = &bytes[12..riff_end];
    while !remaining.is_empty() {
        ensure!(remaining.len() >= 8, "Truncated WAVE chunk header");
        let id = &remaining[..4];
        let size = u32_le(remaining, 4) as usize;
        remaining = &remaining[8..];
        ensure!(
            size <= remaining.len(),
            tr!("WAVE-Block überschreitet die RIFF-Grenze", "WAVE chunk extends beyond RIFF extent")
        );
        let padding = size % 2;
        if padding == 1 && trailing_bytes == 0 && size == remaining.len() {
            skipped_final_padding = true;
        } else {
            ensure!(
                size.checked_add(padding).is_some_and(|padded| padded <= remaining.len()),
                tr!("Ausrichtungsbyte eines WAVE-Blocks fehlt", "WAVE chunk lacks its pad byte")
            );
        }
        let payload = &remaining[..size];
        match id {
            b"fmt " => {
                ensure!(format.is_none(), "Duplicate WAVE fmt chunk");
                format = Some(Format::parse(payload)?);
            }
            b"data" => {
                ensure!(data.is_none(), "Multiple WAVE data chunks are unsupported");
                data = Some(payload);
            }
            _ => {}
        }
        remaining = &remaining[(size + padding).min(remaining.len())..];
    }
    ensure!(
        declared_end <= bytes.len() || skipped_final_padding,
        tr!("WAVE-RIFF-Größe passt nicht zur Dateigröße", "WAVE RIFF length does not match file size")
    );

    let format = format.context("WAVE file has no fmt chunk")?;
    let data = data.context("WAVE file has no data chunk")?;
    ensure!(
        !data.is_empty() && data.len().is_multiple_of(format.frame_bytes),
        "Empty or incomplete WAVE frames"
    );

    let frames = data.len() / format.frame_bytes;
    let mut dataset = Dataset {
        format: "WAV".into(),
        ..Default::default()
    };
    dataset.notes.push(
        tr!(
            "WAV-Amplituden beziehen sich auf die digitale Vollaussteuerung; keine physikalische Kalibrierung.",
            "WAV amplitudes are relative to digital full scale; no physical calibration."
        )
        .into(),
    );
    if trailing_bytes > 0 {
        dataset.notes.push(tr_fmt!(
            "{trailing_bytes} Bytes nach dem WAVE-RIFF-Bereich ignoriert.",
            "Ignored {trailing_bytes} bytes after the WAVE RIFF extent."
        ));
    }
    dataset.metadata.origin = "RIFF/WAVE".into();
    let properties = &mut dataset.metadata.properties;
    properties.insert(
        "wav_encoding".into(),
        match format.encoding {
            Encoding::Pcm => "PCM",
            Encoding::Float => "IEEE float",
        }
        .into(),
    );
    properties.insert("wav_sample_bits".into(), format.bits.to_string());
    properties.insert("wav_valid_bits".into(), format.valid_bits.to_string());
    properties.insert("wav_amplitude_reference".into(), "digital full scale".into());
    if let Some(mask) = format.channel_mask {
        properties.insert("wav_channel_mask".into(), format!("{mask:#010x}"));
    }

    let dx = f64::from(format.rate).recip();
    for index in 0..format.channels {
        let mut values = Vec::new();
        values.try_reserve_exact(frames).context("Not enough memory for WAVE samples")?;
        dataset.channels.push(Channel {
            name: format!("Audio {}", index + 1),
            unit: "1".into(),
            comment: String::new(),
            values,
            x: XAxis::Uniform { dx, x0: 0.0 },
            x_is_time: true,
            x_unit: "s".into(),
            source_x_unit: "s".into(),
            metadata: ChannelMetadata::default(),
        });
    }

    let mut has_nonfinite = false;
    let width = usize::from(format.bits / 8);
    for audio_frame in data.chunks_exact(format.frame_bytes) {
        for (samples, channel) in audio_frame.chunks_exact(width).zip(&mut dataset.channels) {
            let value = format.sample(samples)?;
            channel.values.push(value);
            has_nonfinite |= !value.is_finite();
        }
    }

    if has_nonfinite {
        dataset.warn_import(
            tr!(
                "WAV enthält nicht endliche Float-Samples; Originalwerte beibehalten.",
                "WAV contains non-finite float samples; original values retained."
            )
            .into(),
        );
    }
    Ok(dataset)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wav_accepts_riff_trailer_unknown_size_and_missing_final_pad() {
        let waveform = riff(&descriptor(1, 1, 8), &[128, 192, 64]);
        let mut with_trailer = waveform.clone();
        with_trailer.extend_from_slice(b"trailer");
        let parsed = read_bytes(&with_trailer).unwrap();
        assert_eq!(parsed.channels[0].values, [0.0, 0.5, -0.5]);
        assert!(parsed.notes.iter().any(|note| note.contains("7 Bytes") || note.contains("7 bytes")));
        for size in [0_u32, u32::MAX] {
            let mut unknown_length = waveform.clone();
            unknown_length[4..8].copy_from_slice(&size.to_le_bytes());
            assert_eq!(read_bytes(&unknown_length).unwrap().channels[0].values, parsed.channels[0].values);
        }
        let mut no_pad = waveform;
        no_pad.pop();
        assert_eq!(read_bytes(&no_pad).unwrap().channels[0].values, parsed.channels[0].values);
        let actual_size = (no_pad.len() - 8) as u32;
        no_pad[4..8].copy_from_slice(&actual_size.to_le_bytes());
        assert_eq!(read_bytes(&no_pad).unwrap().channels[0].values, parsed.channels[0].values);
    }

    fn descriptor(encoding: u16, count: u16, bits: u16) -> Vec<u8> {
        let rate = 48_000u32;
        let width = count * (bits / 8);
        [
            encoding.to_le_bytes().as_slice(),
            &count.to_le_bytes(),
            &rate.to_le_bytes(),
            &(rate * u32::from(width)).to_le_bytes(),
            &width.to_le_bytes(),
            &bits.to_le_bytes(),
        ]
        .concat()
    }

    fn chunk(body: &mut Vec<u8>, id: &[u8; 4], bytes: &[u8]) {
        body.extend_from_slice(id);
        body.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        body.extend_from_slice(bytes);
        if !bytes.len().is_multiple_of(2) {
            body.push(0);
        }
    }

    fn riff(format: &[u8], data: &[u8]) -> Vec<u8> {
        let mut body = b"WAVE".to_vec();
        chunk(&mut body, b"JUNK", &[9]);
        chunk(&mut body, b"fmt ", format);
        chunk(&mut body, b"data", data);
        [b"RIFF".as_slice(), &(body.len() as u32).to_le_bytes(), &body].concat()
    }

    #[test]
    fn wav_pcm_interleaves_channels_and_preserves_sample_period_through_loader() {
        let pcm16: Vec<u8> = [-32768_i16, 8192, 16384, -4096].into_iter().flat_map(i16::to_le_bytes).collect();
        let data = riff(&descriptor(1, 2, 16), &pcm16);
        let path = std::env::temp_dir().join(format!(
            "suite-wav-{}-{}.wav",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        std::fs::write(&path, data).unwrap();
        let loaded = crate::io::load(&path);
        std::fs::remove_file(&path).unwrap();
        let crate::io::Loaded::Dataset(dataset, _) = loaded.unwrap() else {
            panic!("expected waveform dataset")
        };
        assert_eq!(dataset.source, path);
        assert_eq!(dataset.channels[0].values, [-1.0, 0.5]);
        assert_eq!(dataset.channels[1].values, [0.25, -0.125]);
        for channel in &dataset.channels {
            assert_eq!(channel.unit, "1");
            assert!(channel.x_is_time);
            assert_eq!(channel.x_at(1), 1.0 / 48_000.0);
        }
    }

    #[test]
    fn wav_pcm_signed_unsigned_and_extended_precision() {
        let pcm8 = read_bytes(&riff(&descriptor(1, 1, 8), &[0, 128, 255])).unwrap();
        assert_eq!(pcm8.channels[0].values, [-1.0, 0.0, 127.0 / 128.0]);
        let pcm24 = read_bytes(&riff(&descriptor(1, 1, 24), &[0, 0, 128, 0, 0, 64, 0, 0, 255])).unwrap();
        assert_eq!(pcm24.channels[0].values, [-1.0, 0.5, -1.0 / 128.0]);

        let mut fmt32 = descriptor(0xfffe, 1, 32);
        fmt32.extend_from_slice(&22u16.to_le_bytes());
        fmt32.extend_from_slice(&24u16.to_le_bytes());
        fmt32.extend_from_slice(&4u32.to_le_bytes());
        fmt32.extend_from_slice(&1u32.to_le_bytes());
        fmt32.extend_from_slice(&GUID_TAIL);
        let pcm32 = read_bytes(&riff(&fmt32, &[0, 0, 0, 128, 0, 0, 0, 64])).unwrap();
        assert_eq!(pcm32.channels[0].values, [-1.0, 0.5]);
        assert_eq!(pcm32.metadata.properties["wav_valid_bits"], "24");
        assert!(read_bytes(&riff(&fmt32, &[1, 0, 0, 128])).is_err());
    }

    #[test]
    fn wav_float_keeps_values_beyond_full_scale_and_warns_on_nonfinite() {
        let data: Vec<u8> = [2.0_f32, -0.125, f32::NAN].into_iter().flat_map(f32::to_le_bytes).collect();
        let wav = read_bytes(&riff(&descriptor(3, 1, 32), &data)).unwrap();
        let values = &wav.channels[0].values;
        assert_eq!(values[..2], [2.0, -0.125]);
        assert!(values[2].is_nan());
        assert_eq!(wav.metadata.import_warnings.len(), 1);
    }

    #[test]
    fn wav_rejects_truncation_partial_frames_compression_and_rf64() {
        let mut data = riff(&descriptor(1, 2, 16), &[0, 0, 0, 0]);
        data.truncate(data.len() - 1);
        assert!(read_bytes(&data).is_err());
        assert!(read_bytes(&riff(&descriptor(1, 2, 16), &[0, 0])).is_err());
        assert!(read_bytes(&riff(&descriptor(6, 1, 8), &[0, 0])).is_err());

        let mut rf64 = riff(&descriptor(1, 2, 16), &[0, 0, 0, 0]);
        rf64[..4].copy_from_slice(b"RF64");
        assert!(looks_like(&rf64));
        assert!(read_bytes(&rf64).is_err());
    }
}
