use std::{fs::File, path::PathBuf, sync::Arc};

use parquet::{
    data_type::{DoubleType, Int64Type},
    file::{
        properties::WriterProperties,
        reader::{FileReader, SerializedFileReader},
        writer::SerializedFileWriter,
    },
    schema::parser::parse_message_type,
};
use scientific_suite::{
    data::{Channel, ComplexComponent, Dataset, ExactIntegers, NamedText, SingleValue, XAxis},
    io::{
        export::{self, ExportOptions},
        parquet as measurements,
    },
};

struct TempFile(PathBuf);
impl TempFile {
    fn new() -> Self {
        Self(std::env::temp_dir().join(format!(
            "suite-parquet-{}-{}.parquet",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        )))
    }
}
impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn channel(name: &str, values: Vec<f64>) -> Channel {
    Channel {
        name: name.into(),
        unit: "A".into(),
        comment: "µs pulses".into(),
        values,
        x: XAxis::Uniform { dx: 0.000001, x0: -0.000001 },
        x_is_time: true,
        x_unit: "s".into(),
        source_x_unit: "µs".into(),
        metadata: Default::default(),
    }
}

#[test]
fn parquet_roundtrip_retains_exact_integers_complex_nan_infinity_and_metadata() {
    let temp = TempFile::new();
    let mut unsigned = channel("Strom 日本語", vec![0.0, u64::MAX as f64]);
    unsigned.metadata.exact_integers = Some(ExactIntegers::Unsigned(vec![0, u64::MAX]));
    unsigned.metadata.complex = Some(ComplexComponent {
        field_type: 4,
        unit: "A".into(),
        values: vec![f64::NAN, f64::INFINITY],
    });
    let mut signed = channel("ADC", vec![i64::MIN as f64, i64::MAX as f64]);
    signed.metadata.exact_integers = Some(ExactIntegers::Signed(vec![i64::MIN, i64::MAX]));
    signed.x = XAxis::Explicit(vec![0.0, 0.003]);
    let mut ds = Dataset {
        source: "pulse.raw".into(),
        channels: vec![unsigned, signed, channel("Empty", vec![])],
        ..Default::default()
    };
    ds.metadata.texts.push(NamedText {
        name: "Aufbau".into(),
        text: "日本語 – 10 mΩ".into(),
        ..Default::default()
    });
    ds.metadata.single_values.push(SingleValue {
        name: "Missing".into(),
        value: f64::NAN,
        ..Default::default()
    });
    export::write_dataset(&ds, &temp.0, &ExportOptions::default()).unwrap();
    let restored = measurements::read_file(&temp.0).unwrap();
    assert_eq!(restored.channels.len(), 3);
    assert!(restored.channels[2].is_empty());
    assert_eq!(restored.channels[0].metadata.exact_integers, ds.channels[0].metadata.exact_integers);
    assert_eq!(restored.channels[1].metadata.exact_integers, ds.channels[1].metadata.exact_integers);
    assert!(restored.channels[0].metadata.complex.as_ref().unwrap().values[0].is_nan());
    assert_eq!(restored.channels[0].metadata.complex.as_ref().unwrap().values[1], f64::INFINITY);
    assert_eq!(restored.channels[1].x_values(), [0.0, 0.003]);
    assert_eq!(restored.metadata.texts[0].text, "日本語 – 10 mΩ");
    assert!(restored.metadata.single_values[0].value.is_nan());
    // Samples are actual typed columns, so other Parquet tools can inspect them.
    let reader = SerializedFileReader::new(File::open(&temp.0).unwrap()).unwrap();
    assert_eq!(reader.metadata().file_metadata().num_rows(), 4);
    assert_eq!(reader.metadata().file_metadata().schema_descr().column(5).name(), "exact_unsigned");
    let metadata = reader.metadata().file_metadata().key_value_metadata().unwrap();
    assert!(!metadata[0].value.as_ref().unwrap().contains("18446744073709551615"));
}

fn write_generic(path: &std::path::Path, with_time: bool, null_integer: bool) {
    let schema = if with_time {
        "message table { REQUIRED DOUBLE time_ms; OPTIONAL INT64 current; }"
    } else {
        "message table { OPTIONAL INT64 current; }"
    };
    let mut writer = SerializedFileWriter::new(
        File::create(path).unwrap(),
        Arc::new(parse_message_type(schema).unwrap()),
        Arc::new(WriterProperties::builder().build()),
    )
    .unwrap();
    let mut group = writer.next_row_group().unwrap();
    if with_time {
        let mut column = group.next_column().unwrap().unwrap();
        column.typed::<DoubleType>().write_batch(&[0.0, 0.5], None, None).unwrap();
        column.close().unwrap();
    }
    let mut column = group.next_column().unwrap().unwrap();
    let values = if null_integer { vec![i64::MAX] } else { vec![1, i64::MAX] };
    let definitions = if null_integer { vec![0, 1] } else { vec![1, 1] };
    column.typed::<Int64Type>().write_batch(&values, Some(&definitions), None).unwrap();
    column.close().unwrap();
    group.close().unwrap();
    writer.close().unwrap();
}

#[test]
fn flat_numeric_parquet_recognizes_declared_time_and_preserves_int64_counts() {
    let temp = TempFile::new();
    write_generic(&temp.0, true, false);
    let ds = measurements::read_file(&temp.0).unwrap();
    assert_eq!(ds.channels.len(), 1);
    assert!(ds.channels[0].x_is_time);
    assert_eq!(ds.channels[0].x_values(), [0.0, 0.0005]);
    assert_eq!(ds.channels[0].metadata.exact_integers, Some(ExactIntegers::Signed(vec![1, i64::MAX])));
}

#[test]
fn flat_numeric_parquet_without_time_has_index_axis_and_sparse_int64_is_rejected() {
    let temp = TempFile::new();
    write_generic(&temp.0, false, false);
    let ds = measurements::read_file(&temp.0).unwrap();
    assert!(!ds.channels[0].x_is_time);
    assert_eq!(ds.channels[0].sample_rate(), None);
    write_generic(&temp.0, false, true);
    let error = measurements::read_file(&temp.0).unwrap_err().to_string();
    assert!(error.contains("sparse 64-bit") || error.contains("64-Bit-Ganzzahlen mit Lücken"));
}

#[test]
fn flat_parquet_small_integers_need_no_exact_adc_metadata() {
    let temp = TempFile::new();
    let schema = parse_message_type("message table { REQUIRED INT64 current; }").unwrap();
    let mut writer = SerializedFileWriter::new(File::create(&temp.0).unwrap(), Arc::new(schema), Arc::new(WriterProperties::builder().build())).unwrap();
    let mut group = writer.next_row_group().unwrap();
    let mut column = group.next_column().unwrap().unwrap();
    column.typed::<Int64Type>().write_batch(&[-12, 0, 1 << 53], None, None).unwrap();
    column.close().unwrap();
    group.close().unwrap();
    writer.close().unwrap();

    let dataset = measurements::read_file(&temp.0).unwrap();
    assert_eq!(dataset.channels[0].values, [-12.0, 0.0, (1_u64 << 53) as f64]);
    assert!(dataset.channels[0].metadata.exact_integers.is_none());
}

#[test]
fn suite_parquet_reads_typed_batches_across_row_groups() {
    let temp = TempFile::new();
    let values = (0..131_200).map(|i| f64::from(i - 55_000)).collect::<Vec<_>>();
    let mut dataset = Dataset::default();
    let mut signal = channel("Long recording", values.clone());
    signal.metadata.complex = Some(ComplexComponent {
        field_type: 4,
        unit: "V".into(),
        values: values.iter().map(|value| -*value).collect(),
    });
    dataset.channels.push(signal);
    measurements::write_dataset(&dataset, &temp.0).unwrap();
    let reader = SerializedFileReader::new(File::open(&temp.0).unwrap()).unwrap();
    assert_eq!(reader.num_row_groups(), 2);
    let restored = measurements::read_file(&temp.0).unwrap();
    assert_eq!(restored.channels[0].values, values);
    assert_eq!(
        restored.channels[0].metadata.complex.as_ref().unwrap().values,
        dataset.channels[0].metadata.complex.as_ref().unwrap().values
    );
}

#[test]
fn parquet_metadata_only_measurements_roundtrip() {
    let temp = TempFile::new();
    let mut ds = Dataset::default();
    ds.metadata.texts.push(NamedText {
        name: "Note".into(),
        text: "No waveform".into(),
        ..Default::default()
    });
    measurements::write_dataset(&ds, &temp.0).unwrap();
    let restored = measurements::read_file(&temp.0).unwrap();
    assert!(restored.channels.is_empty());
    assert_eq!(restored.metadata.texts[0].text, "No waveform");
}

#[test]
fn generic_x_with_frequency_unit_and_unknown_time_suffix_are_not_seconds() {
    for header in ["X_Hz", "time_widgets"] {
        let temp = TempFile::new();
        let schema = format!("message table {{ REQUIRED DOUBLE {header}; REQUIRED DOUBLE amplitude; }}");
        let mut writer = SerializedFileWriter::new(
            File::create(&temp.0).unwrap(),
            Arc::new(parse_message_type(&schema).unwrap()),
            Arc::new(WriterProperties::builder().build()),
        )
        .unwrap();
        let mut group = writer.next_row_group().unwrap();
        for values in [[10.0, 20.0], [1.0, 2.0]] {
            let mut column = group.next_column().unwrap().unwrap();
            column.typed::<DoubleType>().write_batch(&values, None, None).unwrap();
            column.close().unwrap();
        }
        group.close().unwrap();
        writer.close().unwrap();
        let dataset = measurements::read_file(&temp.0).unwrap();
        assert_eq!(dataset.channels.len(), 2);
        assert!(dataset.channels.iter().all(|c| !c.x_is_time && c.sample_rate().is_none()));
        assert_eq!(dataset.channels[0].values, [10.0, 20.0]);
    }
}

#[test]
fn generic_integer_time_outside_exact_float_range_is_rejected() {
    let temp = TempFile::new();
    let schema = "message table { REQUIRED INT64 time_ns; REQUIRED DOUBLE amplitude; }";
    let mut writer = SerializedFileWriter::new(
        File::create(&temp.0).unwrap(),
        Arc::new(parse_message_type(schema).unwrap()),
        Arc::new(WriterProperties::builder().build()),
    )
    .unwrap();
    let mut group = writer.next_row_group().unwrap();
    let mut column = group.next_column().unwrap().unwrap();
    column.typed::<Int64Type>().write_batch(&[i64::MAX - 1000, i64::MAX], None, None).unwrap();
    column.close().unwrap();
    let mut column = group.next_column().unwrap().unwrap();
    column.typed::<DoubleType>().write_batch(&[1.0, 2.0], None, None).unwrap();
    column.close().unwrap();
    group.close().unwrap();
    writer.close().unwrap();
    assert!(
        measurements::read_file(&temp.0)
            .unwrap_err()
            .to_string()
            .contains("64-bit coordinates exceed exact")
    );
}
