//! Parquet measurement interchange with real typed sample columns and a versioned
//! metadata footer. One row per sample avoids resampling independent channels.
use std::{fs::File, path::Path, sync::Arc};

use anyhow::{Context, Result, bail, ensure};
use parquet::{
    basic::{Compression, ConvertedType},
    column::reader::ColumnReaderImpl,
    data_type::{DataType, DoubleType, Int64Type},
    file::{
        metadata::KeyValue,
        properties::WriterProperties,
        reader::{FileReader, RowGroupReader, SerializedFileReader},
        writer::SerializedFileWriter,
    },
    record::Field,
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
        tr!("Ungültige Spalten im Suite-Parquet-Format", "Invalid suite Parquet columns")
    );
    ensure!(
        schema
            .columns()
            .iter()
            .enumerate()
            .all(|(index, column)| { column.max_rep_level() == 0 && column.max_def_level() == i16::from(index >= 4) })
            && schema.column(5).converted_type() == ConvertedType::UINT_64,
        tr!("Ungültige Spaltentypen im Suite-Parquet-Format", "Invalid suite Parquet column types")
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
    for index in 0..reader.num_row_groups() {
        let group = reader.get_row_group(index)?;
        read_measurement_group(&*group, &mut dataset, &lengths)?;
    }
    ensure!(
        dataset.channels.iter().zip(lengths).all(|(c, n)| c.len() == n),
        "Truncated Parquet measurement samples"
    );
    super::export::validate_dataset(&dataset)?;
    Ok(dataset)
}

fn typed_reader<T: DataType>(group: &dyn RowGroupReader, index: usize) -> Result<ColumnReaderImpl<T>> {
    T::get_column_reader(group.get_column_reader(index)?).with_context(|| {
        tr_fmt!(
            "Ungültiger physischer Typ in Parquet-Spalte {index}",
            "Invalid physical type in Parquet column {index}"
        )
    })
}

fn read_required<T: DataType>(reader: &mut ColumnReaderImpl<T>, count: usize) -> Result<Vec<T::T>> {
    let mut values = Vec::new();
    let (records, _, _) = reader.read_records(count, None, None, &mut values)?;
    ensure!(
        records == count && values.len() == count,
        tr!("Unvollständige Parquet-Messspalte", "Incomplete Parquet measurement column")
    );
    Ok(values)
}

fn read_nullable<T: DataType>(reader: &mut ColumnReaderImpl<T>, count: usize) -> Result<Vec<Option<T::T>>> {
    let mut packed = Vec::new();
    let mut definitions = Vec::new();
    let (records, _, _) = reader.read_records(count, Some(&mut definitions), None, &mut packed)?;
    ensure!(
        records == count && definitions.len() == count,
        tr!("Unvollständige optionale Parquet-Spalte", "Incomplete optional Parquet column")
    );
    let mut values = packed.into_iter();
    let decoded = definitions
        .into_iter()
        .map(|definition| match definition {
            0 => Ok(None),
            1 => values.next().map(Some).context(tr!("Fehlender Parquet-Wert", "Missing Parquet value")),
            _ => bail!(tr!("Ungültiges Parquet-Definitionslevel", "Invalid Parquet definition level")),
        })
        .collect::<Result<Vec<_>>>()?;
    ensure!(values.next().is_none(), tr!("Zusätzliche Parquet-Werte", "Extra Parquet values"));
    Ok(decoded)
}

fn read_measurement_group(group: &dyn RowGroupReader, dataset: &mut Dataset, lengths: &[usize]) -> Result<()> {
    let mut channels = typed_reader::<Int64Type>(group, 0)?;
    let mut samples = typed_reader::<Int64Type>(group, 1)?;
    let mut coordinates = typed_reader::<DoubleType>(group, 2)?;
    let mut amplitudes = typed_reader::<DoubleType>(group, 3)?;
    let mut complex = typed_reader::<DoubleType>(group, 4)?;
    let mut unsigned = typed_reader::<Int64Type>(group, 5)?;
    let mut signed = typed_reader::<Int64Type>(group, 6)?;
    let mut remaining = usize::try_from(group.metadata().num_rows())?;
    while remaining > 0 {
        // Keep importer memory bounded even for row groups produced elsewhere.
        let count = remaining.min(16_384);
        let channel_ids = read_required(&mut channels, count)?;
        let sample_ids = read_required(&mut samples, count)?;
        let xs = read_required(&mut coordinates, count)?;
        let ys = read_required(&mut amplitudes, count)?;
        let complex_values = read_nullable(&mut complex, count)?;
        let unsigned_values = read_nullable(&mut unsigned, count)?;
        let signed_values = read_nullable(&mut signed, count)?;
        for i in 0..count {
            let channel_index = usize::try_from(channel_ids[i])?;
            let sample = usize::try_from(sample_ids[i])?;
            let channel = dataset
                .channels
                .get_mut(channel_index)
                .context(tr!("Parquet verweist auf einen unbekannten Kanal", "Parquet references an unknown channel"))?;
            ensure!(
                sample == channel.len() && sample < lengths[channel_index],
                tr!("Parquet-Stichproben unsortiert oder doppelt", "Parquet samples out of order or duplicated")
            );
            match &mut channel.x {
                XAxis::Explicit(values) => values.push(xs[i]),
                XAxis::Uniform { dx, x0 } => ensure!(
                    xs[i] == *x0 + sample as f64 * *dx,
                    tr!("Parquet-X-Achse widerspricht den Metadaten", "Parquet X coordinates disagree with metadata")
                ),
            }
            channel.values.push(ys[i]);
            match (&mut channel.metadata.complex, complex_values[i]) {
                (Some(component), Some(value)) => component.values.push(value),
                (None, None) => (),
                _ => bail!(tr!("Ungültige komplexe Parquet-Messwerte", "Invalid Parquet complex samples")),
            }
            match (&mut channel.metadata.exact_integers, unsigned_values[i], signed_values[i]) {
                (Some(ExactIntegers::Unsigned(values)), Some(value), None) => values.push(value as u64),
                (Some(ExactIntegers::Signed(values)), None, Some(value)) => values.push(value),
                (None, None, None) => (),
                _ => bail!(tr!("Ungültige ADC-Werte im Parquet-Format", "Invalid Parquet ADC counts")),
            }
        }
        remaining -= count;
    }
    Ok(())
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
        if large_integer[i] {
            channel.metadata.exact_integers = exact_signed[i]
                .take()
                .map(ExactIntegers::Signed)
                .or_else(|| exact_unsigned[i].take().map(ExactIntegers::Unsigned));
            ensure!(
                channel.metadata.exact_integers.is_some(),
                tr_fmt!(
                    "Parquet-Spalte '{}': 64-Bit-Ganzzahlen mit Lücken brauchen ein explizites Messschema für exakte Zählwerte",
                    "Parquet column '{}': sparse 64-bit integers require an explicit measurement schema to retain exact counts",
                    channel.name
                )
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
