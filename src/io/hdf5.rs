//! Compressed, lossless measurement HDF5, plus Hartwich converter interoperability.
//!
//! Suite schema 1 stores /channels/000000/{x,y,complex,exact_integers} and JSON
//! headers as UTF-8 attributes. Samples stay binary, including NaN and infinity.
//! External files must use a recognized layout; arbitrary HDF5 arrays are not
//! silently interpreted as current or voltage measurements.

use crate::data::{Channel, ChannelMetadata, ComplexComponent, Dataset, ExactIntegers, XAxis, units};
use anyhow::{Context, Result, bail, ensure};
use hdf5::{
    Dataset as H5Dataset, File, Group, H5Type, Location, LocationType,
    types::{FixedAscii, FixedUnicode, TypeDescriptor, VarLenAscii, VarLenUnicode},
};
use std::{collections::BTreeMap, path::Path, str::FromStr};

const SCHEMA: &str = "scientific_suite_schema";
const HARTWICH_FORMAT: &str = "converted_from_famos_imc3_raw";
const MAX_CHANNELS: usize = 100_000;
const MAX_ATTR_ELEMENTS: usize = 1_000_000;

fn write_string(loc: &Location, key: &str, value: &str) -> Result<()> {
    let value = VarLenUnicode::from_str(value).context("HDF5 attribute contains an embedded NUL")?;
    loc.new_attr::<VarLenUnicode>().shape(()).create(key)?.write_scalar(&value)?;
    Ok(())
}

fn string_attr(loc: &Location, key: &str) -> Result<Option<String>> {
    if !loc.attr_names()?.iter().any(|name| name == key) {
        return Ok(None);
    }
    let attr = loc.attr(key)?;
    ensure!(attr.size() == 1, "HDF5 attribute '{key}' must contain one string");
    let value = match attr.dtype()?.to_descriptor()? {
        TypeDescriptor::VarLenUnicode => attr.read_raw::<VarLenUnicode>()?[0].as_str().to_string(),
        TypeDescriptor::VarLenAscii => attr.read_raw::<VarLenAscii>()?[0].as_str().to_string(),
        TypeDescriptor::FixedAscii(n) if n <= 16_384 => attr.read_raw::<FixedAscii<16_384>>()?[0].as_str().trim_end_matches('\0').to_string(),
        TypeDescriptor::FixedUnicode(n) if n <= 16_384 => attr.read_raw::<FixedUnicode<16_384>>()?[0].as_str().trim_end_matches('\0').to_string(),
        ty => bail!("HDF5 attribute '{key}' must be a supported string, got {ty}"),
    };
    Ok(Some(value))
}

fn required_string(loc: &Location, key: &str) -> Result<String> {
    string_attr(loc, key)?.with_context(|| format!("Required HDF5 attribute '{key}' is missing"))
}

fn write_array<T: H5Type>(group: &Group, name: &str, values: &[T]) -> Result<()> {
    if values.is_empty() {
        group.new_dataset::<T>().shape(0).create(name)?;
    } else {
        group.new_dataset_builder().with_data(values).deflate(6).create(name)?;
    }
    Ok(())
}

fn validate_channel(channel: &Channel) -> Result<()> {
    if let XAxis::Uniform { dx, x0 } = channel.x {
        ensure!(dx.is_finite() && x0.is_finite(), "Channel '{}': uniform X axis must be finite", channel.name);
        ensure!(
            !channel.x_is_time || dx > 0.0,
            "Channel '{}': time-axis interval must be positive",
            channel.name
        );
    }
    if let XAxis::Explicit(x) = &channel.x {
        ensure!(x.len() == channel.len(), "Channel '{}': X and Y sample counts differ", channel.name);
        ensure!(x.iter().all(|v| v.is_finite()), "Channel '{}': X coordinates must be finite", channel.name);
    }
    if let Some(complex) = &channel.metadata.complex {
        ensure!(
            (4..=6).contains(&complex.field_type),
            "Channel '{}': unsupported complex representation",
            channel.name
        );
        ensure!(
            complex.values.len() == channel.len(),
            "Channel '{}': complex component sample counts differ",
            channel.name
        );
    }
    if let Some(exact) = &channel.metadata.exact_integers {
        let len = match exact {
            ExactIntegers::Signed(v) => v.len(),
            ExactIntegers::Unsigned(v) => v.len(),
        };
        ensure!(len == channel.len(), "Channel '{}': integer and physical sample counts differ", channel.name);
    }
    for segment in &channel.metadata.segments {
        ensure!(
            segment.x0.is_finite() && segment.add_time.is_finite(),
            "Channel '{}': segment coordinates must be finite",
            channel.name
        );
        ensure!(
            segment.start.checked_add(segment.len).is_some_and(|end| end <= channel.len()),
            "Channel '{}': metadata segment extends beyond the sample count",
            channel.name
        );
    }
    Ok(())
}

pub fn write_dataset(dataset: &Dataset, path: &Path) -> Result<()> {
    super::write_atomic(path, |temp| write_dataset_to(dataset, temp))
}

fn write_dataset_to(dataset: &Dataset, path: &Path) -> Result<()> {
    ensure!(dataset.channels.len() <= MAX_CHANNELS, "Too many HDF5 channels");
    for channel in &dataset.channels {
        validate_channel(channel)?;
    }
    // Validate JSON before truncating a pre-existing destination.
    let mut header = Dataset {
        source: dataset.source.clone(),
        format: dataset.format.clone(),
        channels: Vec::new(),
        notes: dataset.notes.clone(),
        trigger_time: dataset.trigger_time.clone(),
        metadata: dataset.metadata.clone(),
    };
    // Scalar measurement metadata stays binary too; Inf must not become NaN.
    let single_values: Vec<f64> = header
        .metadata
        .single_values
        .iter_mut()
        .map(|single| {
            let value = single.value;
            single.value = 0.0;
            value
        })
        .collect();
    let header = serde_json::to_string(&header)?;
    let _: Dataset = serde_json::from_str(&header).context("Dataset metadata cannot be represented in the HDF5 header")?;
    let mut channel_headers = Vec::with_capacity(dataset.channels.len());
    for channel in &dataset.channels {
        // Header construction deliberately does not clone measurement arrays.
        let header = Channel {
            name: channel.name.clone(),
            unit: channel.unit.clone(),
            comment: channel.comment.clone(),
            values: Vec::new(),
            x: match channel.x {
                XAxis::Uniform { dx, x0 } => XAxis::Uniform { dx, x0 },
                XAxis::Explicit(_) => XAxis::Explicit(Vec::new()),
            },
            x_is_time: channel.x_is_time,
            x_unit: channel.x_unit.clone(),
            source_x_unit: channel.source_x_unit.clone(),
            metadata: ChannelMetadata {
                group: channel.metadata.group,
                trigger_time: channel.metadata.trigger_time.clone(),
                properties: channel.metadata.properties.clone(),
                segments: channel.metadata.segments.clone(),
                derivation: channel.metadata.derivation.clone(),
                exact_integers: None,
                complex: channel.metadata.complex.as_ref().map(|complex| ComplexComponent {
                    field_type: complex.field_type,
                    unit: complex.unit.clone(),
                    values: Vec::new(),
                }),
            },
        };
        let header = serde_json::to_string(&header)?;
        let _: Channel = serde_json::from_str(&header).context("Channel metadata cannot be represented in the HDF5 header")?;
        channel_headers.push(header);
    }
    let file = File::create(path).with_context(|| format!("Cannot create HDF5 '{}':", path.display()))?;
    write_string(&file, SCHEMA, "1")?;
    write_string(&file, "dataset_json", &header)?;
    if !single_values.is_empty() {
        write_array(&file.group("/")?, "single_value_values", &single_values)?;
    }
    let channels = file.create_group("channels")?;
    for (index, (channel, header)) in dataset.channels.iter().zip(channel_headers).enumerate() {
        let group = channels.create_group(&format!("{index:06}"))?;
        write_string(&group, "channel_json", &header)?;
        write_array(&group, "x", &channel.x_values())?;
        write_array(&group, "y", &channel.values)?;
        if let Some(complex) = &channel.metadata.complex {
            write_array(&group, "complex", &complex.values)?;
        }
        if let Some(exact) = &channel.metadata.exact_integers {
            match exact {
                ExactIntegers::Signed(values) => write_array(&group, "exact_integers", values)?,
                ExactIntegers::Unsigned(values) => write_array(&group, "exact_integers", values)?,
            }
        }
    }
    file.flush()?;
    Ok(())
}

fn numeric_values(ds: &H5Dataset) -> Result<Vec<f64>> {
    ensure!(
        ds.ndim() == 1,
        "HDF5 '{}' has {} dimensions; only one-dimensional measurement arrays are supported",
        ds.name(),
        ds.ndim()
    );
    ensure!(
        matches!(
            ds.dtype()?.to_descriptor()?,
            TypeDescriptor::Float(_) | TypeDescriptor::Integer(_) | TypeDescriptor::Unsigned(_)
        ),
        "HDF5 '{}' is not a real numeric measurement array",
        ds.name()
    );
    ds.read_raw::<f64>().with_context(|| format!("Cannot read numeric HDF5 '{}'", ds.name()))
}

fn read_suite(file: &File) -> Result<Dataset> {
    ensure!(required_string(file, SCHEMA)? == "1", "Unsupported Scientific Suite HDF5 schema version");
    let mut dataset: Dataset = serde_json::from_str(&required_string(file, "dataset_json")?).context("Invalid HDF5 dataset header")?;
    ensure!(dataset.channels.is_empty(), "HDF5 dataset header must not contain channel arrays");
    if file.link_exists("single_value_values") {
        let values = numeric_values(&file.dataset("single_value_values")?)?;
        ensure!(
            values.len() == dataset.metadata.single_values.len(),
            "HDF5 single-value metadata length mismatch"
        );
        for (single, value) in dataset.metadata.single_values.iter_mut().zip(values) {
            single.value = value;
        }
    }
    let group = file.group("channels").context("HDF5 channel group missing")?;
    let mut names = group.member_names()?;
    ensure!(names.len() <= MAX_CHANNELS, "Too many HDF5 channels");
    names.sort();
    for name in names {
        ensure!(
            group.loc_type_by_name(&name)? == LocationType::Group,
            "Suite HDF5 channel '{name}' is not a group"
        );
        let group = group.group(&name)?;
        let mut channel: Channel = serde_json::from_str(&required_string(&group, "channel_json")?).context("Invalid HDF5 channel header")?;
        ensure!(channel.values.is_empty(), "HDF5 channel header must not contain sample arrays");
        channel.values = numeric_values(&group.dataset("y")?)?;
        let x = numeric_values(&group.dataset("x")?)?;
        ensure!(x.len() == channel.len(), "HDF5 channel '{}': X/Y length mismatch", channel.name);
        if matches!(channel.x, XAxis::Explicit(_)) {
            channel.x = XAxis::Explicit(x);
        } else {
            ensure!(
                x.iter().enumerate().all(|(i, value)| *value == channel.x_at(i)),
                "HDF5 channel '{}': stored X array conflicts with uniform-axis metadata",
                channel.name
            );
        }
        if let Some(complex) = &mut channel.metadata.complex {
            complex.values = numeric_values(&group.dataset("complex").context("HDF5 complex component missing")?)?;
        } else {
            ensure!(!group.link_exists("complex"), "Unexpected HDF5 complex data without representation metadata");
        }
        if group.link_exists("exact_integers") {
            let values = group.dataset("exact_integers")?;
            ensure!(values.ndim() == 1, "HDF5 exact integers must be one-dimensional");
            channel.metadata.exact_integers = Some(match values.dtype()?.to_descriptor()? {
                TypeDescriptor::Integer(_) => ExactIntegers::Signed(values.read_raw::<i64>()?),
                TypeDescriptor::Unsigned(_) => ExactIntegers::Unsigned(values.read_raw::<u64>()?),
                _ => bail!("HDF5 exact integer array has a non-integer datatype"),
            });
        }
        validate_channel(&channel)?;
        dataset.channels.push(channel);
    }
    Ok(dataset)
}

fn attributes(loc: &Location) -> Result<BTreeMap<String, String>> {
    let mut result = BTreeMap::new();
    for name in loc.attr_names()? {
        let attr = loc.attr(&name)?;
        ensure!(attr.size() <= MAX_ATTR_ELEMENTS, "HDF5 attribute '{name}' is too large");
        let value = match attr.dtype()?.to_descriptor()? {
            TypeDescriptor::VarLenUnicode | TypeDescriptor::VarLenAscii | TypeDescriptor::FixedAscii(_) | TypeDescriptor::FixedUnicode(_)
                if attr.size() == 1 =>
            {
                required_string(loc, &name)?
            }
            TypeDescriptor::Float(_) => attr.read_raw::<f64>()?.iter().map(ToString::to_string).collect::<Vec<_>>().join(","),
            TypeDescriptor::Integer(_) => attr.read_raw::<i64>()?.iter().map(ToString::to_string).collect::<Vec<_>>().join(","),
            TypeDescriptor::Unsigned(_) => attr.read_raw::<u64>()?.iter().map(ToString::to_string).collect::<Vec<_>>().join(","),
            TypeDescriptor::VarLenUnicode => serde_json::to_string(&attr.read_raw::<VarLenUnicode>()?.iter().map(|s| s.as_str()).collect::<Vec<_>>())?,
            TypeDescriptor::VarLenAscii => serde_json::to_string(&attr.read_raw::<VarLenAscii>()?.iter().map(|s| s.as_str()).collect::<Vec<_>>())?,
            ty => format!("[unsupported HDF5 attribute type: {ty}]"),
        };
        result.insert(name, value);
    }
    Ok(result)
}

fn number(props: &BTreeMap<String, String>, keys: &[&str], default: f64) -> Result<f64> {
    let Some((key, value)) = keys.iter().find_map(|key| props.get(*key).map(|value| (*key, value))) else {
        return Ok(default);
    };
    let n: f64 = value.parse().with_context(|| format!("Invalid HDF5 axis attribute '{key}'"))?;
    ensure!(n.is_finite(), "Nonfinite HDF5 axis attribute '{key}'");
    Ok(n)
}

fn external_channel(name: &str, values: H5Dataset, time: Option<H5Dataset>, extra_props: BTreeMap<String, String>) -> Result<Channel> {
    let mut props = extra_props;
    props.extend(attributes(&values)?);
    if let Some(time) = &time {
        for (key, value) in attributes(time)? {
            if matches!(key.as_str(), "Xunit" | "x_unit") {
                props.entry(key.clone()).or_insert_with(|| value.clone());
            }
            props.insert(format!("time.{key}"), value);
        }
    }
    let samples = numeric_values(&values)?;
    let source_unit = props.get("Xunit").or_else(|| props.get("x_unit")).cloned().unwrap_or_else(|| "index".into());
    let factor = units::time_unit_to_seconds(&source_unit);
    let f = factor.unwrap_or(1.0);
    let x = if let Some(time) = time {
        let mut x = numeric_values(&time)?;
        ensure!(x.len() == samples.len(), "HDF5 channel '{name}': time/value length mismatch");
        // The reference writer stores explicit time in the source X unit.
        x.iter_mut().for_each(|x| *x *= f);
        XAxis::Explicit(x)
    } else {
        let dx = number(&props, &["Xdelta", "x_delta", "dx"], 1.0)? * f;
        let x0 = number(&props, &["Xoffset", "X0", "x0"], 0.0)? * f;
        ensure!(dx.is_finite() && dx != 0.0 && x0.is_finite(), "Invalid HDF5 axis scale");
        XAxis::Uniform { dx, x0 }
    };
    let exact = match values.dtype()?.to_descriptor()? {
        TypeDescriptor::Integer(_) => Some(ExactIntegers::Signed(values.read_raw::<i64>()?)),
        TypeDescriptor::Unsigned(_) => Some(ExactIntegers::Unsigned(values.read_raw::<u64>()?)),
        _ => None,
    };
    let channel = Channel {
        name: props.get("name").cloned().unwrap_or_else(|| name.into()),
        unit: props.get("Yunit").or_else(|| props.get("unit")).cloned().unwrap_or_default(),
        comment: props.get("comment").cloned().unwrap_or_default(),
        values: samples,
        x,
        x_is_time: factor.is_some(),
        x_unit: if factor.is_some() { "s".into() } else { source_unit.clone() },
        source_x_unit: source_unit,
        metadata: crate::data::ChannelMetadata {
            properties: props,
            exact_integers: exact,
            ..Default::default()
        },
    };
    validate_channel(&channel)?;
    Ok(channel)
}

fn read_external(file: &File) -> Result<Dataset> {
    let mut ds = Dataset {
        format: "HDF5".into(),
        ..Default::default()
    };
    ds.metadata.properties = attributes(file)?;
    if string_attr(file, "format")?.as_deref() == Some(HARTWICH_FORMAT) {
        let root = file.group("/")?;
        let mut names = root.member_names()?;
        ensure!(names.len() <= MAX_CHANNELS * 2, "Too many HDF5 datasets");
        names.sort();
        for name in &names {
            ensure!(
                root.loc_type_by_name(name)? == LocationType::Dataset,
                "Unsupported Hartwich HDF5 hierarchy at '{name}': expected root measurement datasets"
            );
            if name.strip_suffix("_time").is_some_and(|base| names.iter().any(|other| other == base)) {
                continue;
            }
            let time_name = format!("{name}_time");
            let time = names.iter().any(|other| other == &time_name).then(|| root.dataset(&time_name)).transpose()?;
            ds.channels.push(external_channel(name, root.dataset(name)?, time, BTreeMap::new())?);
        }
    } else if file.link_exists("channels") {
        // A common explicit interchange layout: /channels/name/{value,time}.
        // Its shape identifies the role; arbitrary nested arrays stay unsupported.
        let group = file.group("channels").context("HDF5 /channels is not a group")?;
        let mut names = group.member_names()?;
        ensure!(names.len() <= MAX_CHANNELS, "Too many HDF5 channels");
        names.sort();
        for name in names {
            let channel = group.group(&name).with_context(|| format!("HDF5 /channels/{name} must be a group"))?;
            let values_name = if channel.link_exists("value") { "value" } else { "values" };
            let values = channel
                .dataset(values_name)
                .with_context(|| format!("HDF5 /channels/{name} lacks a value/values measurement array"))?;
            let time = channel.link_exists("time").then(|| channel.dataset("time")).transpose()?;
            let props = attributes(&channel)?;
            let mut imported = external_channel(&name, values, time, props)?;
            if channel.link_exists("raw") {
                let raw = channel.dataset("raw")?;
                ensure!(
                    raw.ndim() == 1 && raw.size() == imported.len(),
                    "HDF5 channel '{name}': raw/value length mismatch"
                );
                imported.metadata.exact_integers = match raw.dtype()?.to_descriptor()? {
                    TypeDescriptor::Integer(_) => Some(ExactIntegers::Signed(raw.read_raw::<i64>()?)),
                    TypeDescriptor::Unsigned(_) => Some(ExactIntegers::Unsigned(raw.read_raw::<u64>()?)),
                    TypeDescriptor::Float(_) => {
                        ds.warn_import(format!(
                            "HDF5 channel '{name}': physical values imported; auxiliary floating raw array is not retained separately."
                        ));
                        imported.metadata.exact_integers
                    }
                    _ => bail!("HDF5 channel '{name}': unsupported raw-array datatype"),
                };
            }
            validate_channel(&imported)?;
            ds.channels.push(imported);
        }
    } else {
        bail!("Unsupported HDF5 layout: expected Scientific Suite schema 1, Hartwich FAMOS converter root datasets, or /channels/name/value groups");
    }
    ensure!(!ds.channels.is_empty(), "HDF5 contains no supported measurement channels");
    Ok(ds)
}

pub fn read_file(path: &Path) -> Result<Dataset> {
    let file = File::open(path).with_context(|| format!("Cannot open HDF5 '{}'", path.display()))?;
    let mut dataset = if string_attr(&file, SCHEMA)?.is_some() {
        read_suite(&file)?
    } else {
        read_external(&file)?
    };
    dataset.source = path.to_path_buf();
    Ok(dataset)
}
