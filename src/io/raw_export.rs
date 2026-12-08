//! General FAMOS IMC2 writer, independently implemented from the documented key model.
//! Values are exported as physical IEEE-754 doubles (CR transform disabled). Original
//! exact ADC counts use their integer storage and calibration when still consistent.
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

use anyhow::{Context, Result, ensure};
use chrono::{Datelike, Timelike};

use crate::data::{Channel, Dataset, ExactIntegers, Segment, XAxis, units};

pub fn write_dataset(ds: &Dataset, path: &Path) -> Result<()> {
    let bytes = encode_dataset(ds)?;
    super::write_atomic(path, |temp| Ok(fs::write(temp, bytes)?)).with_context(|| {
        tr_fmt!(
            "FAMOS-Datei '{}' konnte nicht geschrieben werden",
            "Could not write FAMOS file '{}'",
            path.display()
        )
    })
}

pub fn encode_dataset(ds: &Dataset) -> Result<Vec<u8>> {
    super::export::validate_dataset(ds)?;
    ensure!(
        !ds.channels.is_empty() || !ds.metadata.texts.is_empty() || !ds.metadata.single_values.is_empty(),
        "FAMOS export requires channels, texts or scalar measurements"
    );
    let mut output = Vec::new();
    let mut payload = Vec::new();
    let mut group_ids: BTreeSet<i64> = ds.metadata.groups.keys().copied().collect();
    group_ids.extend(ds.channels.iter().map(|c| c.metadata.group).filter(|i| *i != 0));
    group_ids.extend(ds.metadata.texts.iter().map(|t| t.group).filter(|i| *i != 0));
    group_ids.extend(ds.metadata.single_values.iter().map(|v| v.group).filter(|i| *i != 0));
    ensure!(group_ids.iter().all(|i| *i >= 0), "FAMOS group indices must be non-negative");
    let groups: BTreeMap<_, _> = group_ids
        .into_iter()
        .enumerate()
        .map(|(i, original)| Ok((original, i64::try_from(i + 1)?)))
        .collect::<Result<_>>()?;
    let group_index = |original: i64| groups.get(&original).copied().unwrap_or(0);
    key(&mut output, "CF", 2, b"1");
    key(&mut output, "CK", 1, b"1,1");
    key(
        &mut output,
        "NL",
        1,
        format!("65001,{}", if ds.metadata.language.is_empty() { "0x0000" } else { &ds.metadata.language }).as_bytes(),
    );
    let origin = ds.metadata.properties.get("imc_origin_generator").map(String::as_str).unwrap_or_else(|| {
        if ds.metadata.origin.is_empty() {
            crate::APP_NAME
        } else {
            &ds.metadata.origin
        }
    });
    let origin_flag = ds
        .metadata
        .properties
        .get("imc_origin_flag")
        .and_then(|value| value.parse::<i64>().ok())
        .unwrap_or(1);
    key(&mut output, "NO", 1, &[format!("{origin_flag},").as_bytes(), &sized(origin), b",0,"].concat());
    for (original, index) in &groups {
        let group = ds.metadata.groups.get(original).cloned().unwrap_or_default();
        key(
            &mut output,
            "CB",
            1,
            &[format!("{index},").as_bytes(), &sized(&group.name), b",", &sized(&group.comment)].concat(),
        );
    }
    for text in &ds.metadata.texts {
        ensure!(text.group >= 0, "FAMOS group indices must be non-negative");
        key(
            &mut output,
            "CT",
            1,
            &[
                format!("{},", group_index(text.group)).as_bytes(),
                &sized(&text.name),
                b",",
                &sized(&text.text),
                b",",
                &sized(&text.comment),
            ]
            .concat(),
        );
    }
    for value in &ds.metadata.single_values {
        ensure!(value.group >= 0, "FAMOS group indices must be non-negative");
        key(
            &mut output,
            "CI",
            1,
            &[
                format!("{},8,", group_index(value.group)).as_bytes(),
                &sized(&value.name),
                b",",
                &value.value.to_le_bytes(),
                b",",
                &sized(&value.unit),
                b",",
                &sized(&value.comment),
                b",",
                &0.0f64.to_le_bytes(),
            ]
            .concat(),
        );
    }

    let mut buffer_ref = 0i64;
    for channel in &ds.channels {
        ensure!(!channel.is_empty(), "Channel '{}': FAMOS cannot represent an empty sample buffer", channel.name);
        ensure!(channel.metadata.group >= 0, "Channel '{}': negative group index", channel.name);
        let segments = channel_segments(channel)?;
        let axis_unit = if !channel.x_is_time && channel.x_unit.is_empty() {
            "index"
        } else {
            &channel.x_unit
        };
        ensure!(
            channel.x_is_time == units::time_unit_to_seconds(axis_unit).is_some(),
            "Channel '{}': X time flag and unit disagree; correct the axis unit before RAW export",
            channel.name
        );
        // A segmented time series can be represented by CD + Cb even if its common
        // data model uses Explicit to describe acquisition gaps.
        let regular = match &channel.x {
            XAxis::Uniform { dx, x0 } => {
                ensure!(
                    segments_match_axis(channel, &segments, *dx),
                    "Channel '{}': acquisition segment metadata disagrees with the current X axis; clear stale segments before RAW export",
                    channel.name
                );
                Some((*dx, *x0))
            }
            XAxis::Explicit(_) => segmented_uniform_axis(channel, &segments),
        };
        let complex = channel.metadata.complex.as_ref();
        ensure!(
            complex.is_none() || regular.is_some(),
            "Channel '{}': FAMOS complex values require a uniform or segmented uniform X axis; use JSON/HDF5 for arbitrary complex XY data",
            channel.name
        );
        let field_type = complex.map(|c| c.field_type).unwrap_or(if regular.is_some() { 1 } else { 3 });
        let component_count = if complex.is_some() || regular.is_none() { 2 } else { 1 };
        let dimension = if field_type == 1 { 1 } else { 2 };
        key(&mut output, "CG", 1, format!("{component_count},{field_type},{dimension}").as_bytes());
        if let Some((dx, x0)) = regular {
            ensure!(dx > 0.0, "Channel '{}': sampling interval must be positive", channel.name);
            key(
                &mut output,
                "CD",
                2,
                &[
                    format!("{dx:.17e},1,").as_bytes(),
                    &sized(axis_unit),
                    format!(",0,{},0,{x0:.17e},1", usize::from(segments.len() > 1)).as_bytes(),
                ]
                .concat(),
            );
        }
        if let Some(trigger) = channel.metadata.trigger_time.as_deref().or(ds.trigger_time.as_deref()) {
            let trigger = super::export::parse_trigger(trigger)?;
            // Import has already incorporated the first buffer's AddTime.
            let trigger = super::export::timestamp_at(trigger, -segments[0].add_time)?;
            let second = trigger.second() as f64 + trigger.nanosecond() as f64 * 1e-9;
            key(
                &mut output,
                "NT",
                1,
                format!(
                    "{},{},{},{},{},{second:.9}",
                    trigger.day(),
                    trigger.month(),
                    trigger.year(),
                    trigger.hour(),
                    trigger.minute()
                )
                .as_bytes(),
            );
        }
        let primary = sample_storage(channel)?;
        component(&mut output, &mut payload, &mut buffer_ref, 1, &primary, &channel.unit, &segments)?;
        key(
            &mut output,
            "CN",
            1,
            &[
                format!("{},0,0,", group_index(channel.metadata.group)).as_bytes(),
                &sized(&channel.name),
                b",",
                &sized(&channel.comment),
            ]
            .concat(),
        );
        if let Some(component_data) = complex {
            let secondary = Storage::physical(&component_data.values);
            component(&mut output, &mut payload, &mut buffer_ref, 2, &secondary, &component_data.unit, &segments)?;
        } else if regular.is_none() {
            let x = channel.x_values();
            let secondary = Storage::physical(&x);
            component(&mut output, &mut payload, &mut buffer_ref, 2, &secondary, axis_unit, &segments)?;
        }
    }
    if !payload.is_empty() {
        key(&mut output, "CS", 1, &[b"1,".as_slice(), &payload].concat());
    }
    Ok(output)
}

struct Storage {
    bytes: Vec<u8>,
    format: i64,
    transform: bool,
    factor: f64,
    offset: f64,
}

impl Storage {
    fn physical(values: &[f64]) -> Self {
        Self {
            bytes: values.iter().flat_map(|x| x.to_le_bytes()).collect(),
            format: 8,
            transform: false,
            factor: 1.0,
            offset: 0.0,
        }
    }
}

fn sample_storage(channel: &Channel) -> Result<Storage> {
    let Some(exact) = &channel.metadata.exact_integers else {
        return Ok(Storage::physical(&channel.values));
    };
    let property = |name: &str, raw_name: &str, fallback: f64| -> Result<f64> {
        channel
            .metadata
            .properties
            .get(name)
            .or_else(|| channel.metadata.properties.get(raw_name))
            .map(|s| {
                s.parse().with_context(|| {
                    tr_fmt!(
                        "Kanal '{}': ungültiger Skalierungswert {name}",
                        "Channel '{}': invalid calibration value {name}",
                        channel.name
                    )
                })
            })
            .unwrap_or(Ok(fallback))
    };
    let properties = &channel.metadata.properties;
    let explicit_transform = properties.get("transform").map(|value| matches!(value.as_str(), "true" | "1"));
    // IMC3 records its calibration separately and always applies it.
    let use_scale = explicit_transform.unwrap_or_else(|| properties.contains_key("raw_scale") || properties.contains_key("raw_offset"));
    let factor = if use_scale { property("factor", "raw_scale", 1.0)? } else { 1.0 };
    let offset = if use_scale { property("offset", "raw_offset", 0.0)? } else { 0.0 };
    let transform = explicit_transform.unwrap_or(factor != 1.0 || offset != 0.0);
    ensure!(
        factor.is_finite() && offset.is_finite(),
        "Channel '{}': invalid integer calibration",
        channel.name
    );
    let (bytes, format, physical): (Vec<u8>, _, Vec<f64>) = match exact {
        ExactIntegers::Unsigned(values) => (
            values.iter().flat_map(|v| v.to_le_bytes()).collect(),
            12,
            values.iter().map(|v| *v as f64 * factor + offset).collect(),
        ),
        ExactIntegers::Signed(values) => (
            values.iter().flat_map(|v| v.to_le_bytes()).collect(),
            14,
            values.iter().map(|v| *v as f64 * factor + offset).collect(),
        ),
    };
    ensure!(
        physical.iter().zip(&channel.values).all(|(a, b)| a == b || a.is_nan() && b.is_nan()),
        "Channel '{}': exact ADC counts disagree with physical values; clear stale integer metadata or use JSON/HDF5",
        channel.name
    );
    Ok(Storage {
        bytes,
        format,
        transform,
        factor,
        offset,
    })
}

fn channel_segments(channel: &Channel) -> Result<Vec<Segment>> {
    if channel.metadata.segments.is_empty() {
        return Ok(vec![Segment {
            start: 0,
            len: channel.len(),
            x0: channel.x_at(0),
            add_time: 0.0,
        }]);
    }
    let mut end = 0;
    for segment in &channel.metadata.segments {
        ensure!(
            segment.start == end && segment.len > 0,
            "Channel '{}': segments must cover samples contiguously",
            channel.name
        );
        end = segment.start.checked_add(segment.len).context("Segment length overflow")?;
    }
    ensure!(end == channel.len(), "Channel '{}': segments do not cover every sample", channel.name);
    Ok(channel.metadata.segments.clone())
}

fn segmented_uniform_axis(channel: &Channel, segments: &[Segment]) -> Option<(f64, f64)> {
    if channel.metadata.segments.is_empty() {
        return None;
    }
    let dx = segments.iter().find(|s| s.len > 1).map(|s| channel.x_at(s.start + 1) - channel.x_at(s.start))?;
    if !dx.is_finite() || dx <= 0.0 {
        return None;
    }
    segments_match_axis(channel, segments, dx).then_some((dx, segments[0].x0))
}

fn segments_match_axis(channel: &Channel, segments: &[Segment], dx: f64) -> bool {
    let add0 = segments[0].add_time;
    segments.iter().all(|s| {
        (0..s.len).all(|i| {
            let expected = s.x0 + if channel.x_is_time { s.add_time - add0 } else { 0.0 } + i as f64 * dx;
            let actual = channel.x_at(s.start + i);
            (expected - actual).abs() <= 1e-10 * expected.abs().max(actual.abs()).max(dx.abs()).max(1.0)
        })
    })
}

fn component(output: &mut Vec<u8>, payload: &mut Vec<u8>, buffer_ref: &mut i64, index: i64, storage: &Storage, unit: &str, segments: &[Segment]) -> Result<()> {
    *buffer_ref = buffer_ref.checked_add(1).context("Too many sample buffers")?;
    let reference = *buffer_ref;
    key(output, "CC", 1, format!("{index},1").as_bytes());
    key(output, "CP", 1, format!("{reference},8,{},64,0,0,1,0", storage.format).as_bytes());
    let offset = payload.len();
    payload.extend_from_slice(&storage.bytes);
    let mut buffer_info = format!("{},0,", segments.len());
    for segment in segments {
        let len = segment.len.checked_mul(8).context("FAMOS buffer size overflow")?;
        ensure!(len <= 2_000_000_000, "FAMOS segment exceeds 2 GB; split it into smaller acquisition segments");
        buffer_info.push_str(&format!(
            "{reference},1,{},{len},0,{len},0,{:.17e},{:.17e},,1,",
            offset + segment.start * 8,
            segment.x0,
            segment.add_time
        ));
    }
    // Each buffer has empty UserInfo followed by the new-event flag.
    buffer_info.pop();
    key(output, "Cb", 1, buffer_info.as_bytes());
    key(
        output,
        "CR",
        1,
        &[
            format!("{},{:.17e},{:.17e},1,", u8::from(storage.transform), storage.factor, storage.offset).as_bytes(),
            &sized(unit),
        ]
        .concat(),
    );
    Ok(())
}

fn sized(text: &str) -> Vec<u8> {
    [format!("{},", text.len()).as_bytes(), text.as_bytes()].concat()
}

fn key(output: &mut Vec<u8>, name: &str, version: u32, content: &[u8]) {
    output.extend_from_slice(format!("|{name},{version},{},", content.len()).as_bytes());
    output.extend_from_slice(content);
    output.extend_from_slice(b";\r\n");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::io::imc::{
        self,
        writer::{ImcBuilder, TestChannel, TestData},
    };

    #[test]
    fn raw_writer_sets_reserved_buffer_field_zero_and_writes_event_after_userinfo() {
        let seed = ImcBuilder::new()
            .channel(TestChannel {
                data: TestData::I16(vec![1, 2]),
                ..Default::default()
            })
            .build();
        let (dataset, _) = imc::read_bytes(&seed).unwrap();
        let bytes = encode_dataset(&dataset).unwrap();
        let (keys, _) = imc::keys::tokenize(&bytes).unwrap();
        let fields = keys
            .iter()
            .find(|key| key.name == *b"Cb")
            .unwrap()
            .content
            .split(|&byte| byte == b',')
            .collect::<Vec<_>>();
        assert_eq!(fields[8], b"0");
        assert_eq!(fields[11], b"");
        assert_eq!(fields[12], b"1");
        assert!(imc::parse::parse_structure(&bytes).unwrap().buffers[0].new_event);
    }

    #[test]
    fn raw_writer_uses_imc3_raw_scale_and_offset_for_exact_counts() {
        let seed = ImcBuilder::new()
            .channel(TestChannel {
                data: TestData::I16(vec![1, 2]),
                ..Default::default()
            })
            .build();
        let (mut dataset, _) = imc::read_bytes(&seed).unwrap();
        let channel = &mut dataset.channels[0];
        channel.values = vec![3.0, 5.0];
        channel.metadata.exact_integers = Some(ExactIntegers::Signed(vec![1, 2]));
        channel.metadata.properties.clear();
        channel.metadata.properties.insert("raw_scale".into(), "2".into());
        channel.metadata.properties.insert("raw_offset".into(), "1".into());
        let (decoded, _) = imc::read_bytes(&encode_dataset(&dataset).unwrap()).unwrap();
        assert_eq!(decoded.channels[0].values, [3.0, 5.0]);
        assert_eq!(decoded.channels[0].metadata.exact_integers, Some(ExactIntegers::Signed(vec![1, 2])));
    }
}
