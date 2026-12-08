//! Parquet measurement interchange with real typed sample columns and a versioned
//! metadata footer. One row per sample avoids resampling independent channels.
use std::{fs::File, path::Path, sync::Arc};

use anyhow::{Context, Result, bail, ensure};
use parquet::{
    basic::Compression,
    data_type::{DoubleType, Int64Type},
    file::{
        metadata::KeyValue,
        properties::WriterProperties,
        reader::{FileReader, SerializedFileReader},
        writer::SerializedFileWriter,
    },
    record::{Field, RowAccessor},
    schema::parser::parse_message_type,
};
use serde::{Deserialize, Serialize};

use crate::data::{Channel, Dataset, ExactIntegers, XAxis, units};

const KEY: &str = "scientific_suite.dataset.v1";
const SCHEMA: &str = "message scientific_measurements {
    REQUIRED INT64 channel;
    REQUIRED INT64 sample;
    REQUIRED DOUBLE x;
    REQUIRED DOUBLE value;
    OPTIONAL DOUBLE complex_component;
    OPTIONAL INT64 exact_unsigned (UINT_64);
    OPTIONAL INT64 exact_signed;
}";

#[derive(Serialize, Deserialize)]
struct Header {
    version: u32,
    dataset: Dataset,
    lengths: Vec<usize>,
}

pub fn write_dataset(dataset: &Dataset, path: &Path) -> Result<()> {
    super::write_atomic(path, |temp| write_dataset_to(dataset, temp))
}

fn write_dataset_to(dataset: &Dataset, path: &Path) -> Result<()> {
    super::export::validate_dataset(dataset)?;
    let mut skeleton = dataset.clone();
    let lengths = skeleton.channels.iter().map(Channel::len).collect();
    for channel in &mut skeleton.channels {
        channel.values.clear();
        if let XAxis::Explicit(x) = &mut channel.x {
            x.clear();
        }
        if let Some(component) = &mut channel.metadata.complex {
            component.values.clear();
        }
        if let Some(exact) = &mut channel.metadata.exact_integers {
            match exact {
                ExactIntegers::Signed(v) => v.clear(),
                ExactIntegers::Unsigned(v) => v.clear(),
            }
        }
    }
    let metadata = serde_json::to_string(&Header {
        version: 1,
        dataset: skeleton,
        lengths,
    })?;
    let properties = WriterProperties::builder()
        .set_compression(Compression::ZSTD(Default::default()))
        .set_key_value_metadata(Some(vec![KeyValue::new(KEY.into(), metadata)]))
        .build();
    let mut writer = SerializedFileWriter::new(File::create(path)?, Arc::new(parse_message_type(SCHEMA)?), Arc::new(properties))?;
    // Bound temporary memory and row-group sizes for long high-rate captures.
    const CHUNK: usize = 131_072;
    for (index, channel) in dataset.channels.iter().enumerate() {
        let index = i64::try_from(index).context("Too many channels")?;
        for start in (0..channel.len()).step_by(CHUNK) {
            let end = (start + CHUNK).min(channel.len());
            let count = end - start;
            let mut group = writer.next_row_group()?;
            let mut column = group.next_column()?.context("Missing Parquet channel column")?;
            column.typed::<Int64Type>().write_batch(&vec![index; count], None, None)?;
            column.close()?;
            let indices = (start..end).map(i64::try_from).collect::<std::result::Result<Vec<_>, _>>()?;
            let mut column = group.next_column()?.context("Missing Parquet sample column")?;
            column.typed::<Int64Type>().write_batch(&indices, None, None)?;
            column.close()?;
            let xs: Vec<_> = (start..end).map(|i| channel.x_at(i)).collect();
            let mut column = group.next_column()?.context("Missing Parquet X column")?;
            column.typed::<DoubleType>().write_batch(&xs, None, None)?;
            column.close()?;
            let mut column = group.next_column()?.context("Missing Parquet value column")?;
            column.typed::<DoubleType>().write_batch(&channel.values[start..end], None, None)?;
            column.close()?;
            let mut column = group.next_column()?.context("Missing Parquet complex column")?;
            let (complex, definitions) = if let Some(complex) = &channel.metadata.complex {
                (&complex.values[start..end], vec![1; count])
            } else {
                (&[][..], vec![0; count])
            };
            column.typed::<DoubleType>().write_batch(complex, Some(&definitions), None)?;
            column.close()?;
            let mut column = group.next_column()?.context("Missing Parquet unsigned column")?;
            let (values, definitions) = match &channel.metadata.exact_integers {
                Some(ExactIntegers::Unsigned(v)) => (v[start..end].iter().map(|v| *v as i64).collect::<Vec<_>>(), vec![1; count]),
                _ => (vec![], vec![0; count]),
            };
            column.typed::<Int64Type>().write_batch(&values, Some(&definitions), None)?;
            column.close()?;
            let mut column = group.next_column()?.context("Missing Parquet signed column")?;
            let (values, definitions) = match &channel.metadata.exact_integers {
                Some(ExactIntegers::Signed(v)) => (&v[start..end], vec![1; count]),
                _ => (&[][..], vec![0; count]),
            };
            column.typed::<Int64Type>().write_batch(values, Some(&definitions), None)?;
            column.close()?;
            group.close()?;
        }
    }
    writer.close()?;
    Ok(())
}

pub fn read_file(path: &Path) -> Result<Dataset> {
    let reader = SerializedFileReader::new(File::open(path)?)?;
    let header = reader
        .metadata()
        .file_metadata()
        .key_value_metadata()
        .and_then(|values| values.iter().find(|value| value.key == KEY))
        .and_then(|value| value.value.as_deref());
    let Some(header) = header else {
        return read_numeric_table(reader, path);
    };
    let Header { version, mut dataset, lengths } = serde_json::from_str(header).context("Invalid suite Parquet metadata")?;
    ensure!(version == 1, "Unsupported suite Parquet schema version: {version}");
    ensure!(dataset.channels.len() == lengths.len(), "Parquet metadata channel count mismatch");
    let schema = reader.metadata().file_metadata().schema_descr();
    ensure!(
        schema.num_columns() == 7
            && schema
                .columns()
                .iter()
                .map(|c| c.name())
                .eq(["channel", "sample", "x", "value", "complex_component", "exact_unsigned", "exact_signed"]),
        "Invalid suite Parquet columns"
    );
    // Do not preallocate according to untrusted footer counts.
    let expected_rows = lengths
        .iter()
        .try_fold(0usize, |n, count| n.checked_add(*count))
        .context("Parquet sample count overflow")?;
    ensure!(
        u64::try_from(reader.metadata().file_metadata().num_rows())? == u64::try_from(expected_rows)?,
        "Parquet sample count does not match metadata"
    );
    for row in reader.get_row_iter(None)? {
        let row = row?;
        let channel_index = usize::try_from(row.get_long(0)?)?;
        let sample = usize::try_from(row.get_long(1)?)?;
        let channel = dataset.channels.get_mut(channel_index).context("Parquet references an unknown channel")?;
        ensure!(
            sample == channel.len() && sample < lengths[channel_index],
            "Parquet samples out of order or duplicated"
        );
        let x = row.get_double(2)?;
        match &mut channel.x {
            XAxis::Explicit(xs) => xs.push(x),
            XAxis::Uniform { dx, x0 } => ensure!(x == *x0 + sample as f64 * *dx, "Parquet X coordinates disagree with metadata"),
        }
        channel.values.push(row.get_double(3)?);
        if let Some(complex) = &mut channel.metadata.complex {
            complex.values.push(row.get_double(4)?);
        } else {
            ensure!(row.is_null(4)?, "Unexpected Parquet complex samples");
        }
        match &mut channel.metadata.exact_integers {
            Some(ExactIntegers::Unsigned(v)) => {
                v.push(row.get_ulong(5)?);
                ensure!(row.is_null(6)?, "Mixed exact integer representations");
            }
            Some(ExactIntegers::Signed(v)) => {
                v.push(row.get_long(6)?);
                ensure!(row.is_null(5)?, "Mixed exact integer representations");
            }
            None => ensure!(row.is_null(5)? && row.is_null(6)?, "Unexpected Parquet ADC count"),
        }
    }
    ensure!(
        dataset.channels.iter().zip(lengths).all(|(c, n)| c.len() == n),
        "Truncated Parquet measurement samples"
    );
    super::export::validate_dataset(&dataset)?;
    Ok(dataset)
}

/// Flat numeric tables are also accepted, without assuming that a sample index is
/// a physical clock. Nested values, dates and ambiguous strings fail explicitly.
fn read_numeric_table(reader: SerializedFileReader<File>, path: &Path) -> Result<Dataset> {
    let schema = reader.metadata().file_metadata().schema_descr();
    ensure!(
        schema.root_schema().get_fields().iter().all(|field| field.is_primitive()),
        "Nested Parquet tables require a measurement schema"
    );
    let headers: Vec<_> = schema.columns().iter().map(|column| column.name().to_owned()).collect();
    ensure!(!headers.is_empty(), "Parquet table has no columns");
    let mut values = vec![vec![]; headers.len()];
    let mut exact_signed = vec![Some(vec![]); headers.len()];
    let mut exact_unsigned = vec![Some(vec![]); headers.len()];
    let mut large_integer = vec![false; headers.len()];
    for row in reader.get_row_iter(None)? {
        let row = row?;
        for (i, (_, value)) in row.get_column_iter().enumerate() {
            let numeric = match value {
                Field::Null => f64::NAN,
                Field::Byte(v) => *v as f64,
                Field::Short(v) => *v as f64,
                Field::Int(v) => *v as f64,
                Field::Long(v) => *v as f64,
                Field::UByte(v) => *v as f64,
                Field::UShort(v) => *v as f64,
                Field::UInt(v) => *v as f64,
                Field::ULong(v) => *v as f64,
                Field::Float(v) => *v as f64,
                Field::Double(v) => *v,
                _ => bail!(
                    "Parquet column '{}': only flat numeric columns are supported (dates/timestamps need an explicit numeric time axis)",
                    headers[i]
                ),
            };
            values[i].push(numeric);
            large_integer[i] |= matches!(value, Field::Long(v) if v.unsigned_abs() > (1u64 << 53)) || matches!(value, Field::ULong(v) if *v > (1u64 << 53));
            if let Field::Long(v) = value {
                if let Some(exact) = &mut exact_signed[i] {
                    exact.push(*v);
                }
            } else {
                exact_signed[i] = None;
            }
            if let Field::ULong(v) = value {
                if let Some(exact) = &mut exact_unsigned[i] {
                    exact.push(*v);
                }
            } else {
                exact_unsigned[i] = None;
            }
        }
    }
    let time_declaration = headers
        .iter()
        .enumerate()
        .find_map(|(i, name)| declared_time_factor(name).map(|factor| (i, factor)));
    let time_column = time_declaration.map(|(i, _)| i);
    let time_axis = if let Some(i) = time_column {
        ensure!(
            !large_integer[i],
            "Parquet time column '{}': 64-bit coordinates exceed exact f64 range; convert to relative time with an explicit trigger first",
            headers[i]
        );
        let factor = time_declaration.unwrap().1;
        let xs: Vec<_> = values[i].iter().map(|v| *v * factor).collect();
        ensure!(
            xs.iter().all(|v| v.is_finite()) && xs.windows(2).all(|p| p[1] > p[0]),
            "Parquet time axis must be finite and strictly increasing"
        );
        Some(xs)
    } else {
        None
    };
    let mut dataset = Dataset {
        source: path.into(),
        format: "Parquet numeric table".into(),
        ..Default::default()
    };
    if time_axis.is_none() {
        dataset.warn_import("No declared time column: X is a sample index, not seconds. Set a sampling rate before frequency analysis.".into());
    }
    for (i, column) in values.into_iter().enumerate() {
        if Some(i) == time_column {
            continue;
        }
        let (name, unit) = split_label(&headers[i]);
        let mut channel = Channel {
            name,
            unit,
            comment: String::new(),
            values: column,
            x: time_axis
                .as_ref()
                .map(|x| XAxis::Explicit(x.clone()))
                .unwrap_or(XAxis::Uniform { dx: 1.0, x0: 0.0 }),
            x_is_time: time_axis.is_some(),
            x_unit: if time_axis.is_some() { "s".into() } else { String::new() },
            source_x_unit: time_column
                .and_then(|i| units::detect_time_unit_in_header(&headers[i]).map(|(unit, _)| unit))
                .unwrap_or_default(),
            metadata: Default::default(),
        };
        channel.metadata.exact_integers = exact_signed[i]
            .take()
            .map(ExactIntegers::Signed)
            .or_else(|| exact_unsigned[i].take().map(ExactIntegers::Unsigned));
        if channel.metadata.exact_integers.is_none() {
            ensure!(
                !large_integer[i],
                "Parquet column '{}': sparse 64-bit integers require an explicit measurement schema to retain exact counts",
                channel.name
            );
        }
        dataset.channels.push(channel);
    }
    ensure!(!dataset.channels.is_empty(), "Parquet table contains no measurement columns");
    super::export::validate_dataset(&dataset)?;
    Ok(dataset)
}

fn split_label(label: &str) -> (String, String) {
    if let Some(start) = label.rfind('[').filter(|_| label.ends_with(']')) {
        (label[..start].trim().into(), label[start + 1..label.len() - 1].trim().into())
    } else {
        (label.into(), String::new())
    }
}

fn declared_time_factor(header: &str) -> Option<f64> {
    if !units::looks_like_time_header(header) {
        return None;
    }
    if let Some((_, factor)) = units::detect_time_unit_in_header(header) {
        return Some(factor);
    }
    // An X coordinate may be frequency, distance or angle. Unknown unit suffixes
    // must not turn it into seconds merely because its name begins with X/time.
    matches!(
        header.trim().to_ascii_lowercase().as_str(),
        "t" | "time" | "zeit" | "timestamp" | "zeitstempel" | "sec" | "s"
    )
    .then_some(1.0)
}
