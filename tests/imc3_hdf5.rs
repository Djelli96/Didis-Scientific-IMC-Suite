use hdf5::{
    File,
    types::{FixedAscii, VarLenUnicode},
};
use scientific_suite::{
    data::{Channel, ComplexComponent, Dataset, ExactIntegers, SingleValue, XAxis},
    io::{hdf5 as measurement_hdf5, imc3},
};
use std::{
    path::PathBuf,
    str::FromStr,
    sync::atomic::{AtomicU64, Ordering},
};

fn imc3_metadata(value_type: u32) -> Vec<u8> {
    let mut bytes = b"|imc3,1;|CN1\0Current impulse\0|CM1".to_vec();
    bytes.extend(value_type.to_le_bytes());
    bytes.extend(2.0_f64.to_le_bytes());
    bytes.extend((-1.0_f64).to_le_bytes());
    bytes.extend(1_u16.to_le_bytes());
    bytes.extend(b"A|CC1");
    bytes.extend(0_u32.to_le_bytes());
    bytes.extend(0.25_f64.to_le_bytes());
    bytes.extend(2.0_f64.to_le_bytes());
    bytes.extend(b"ms");
    bytes
}

fn rc5(bytes: &mut Vec<u8>, payload: &[u8]) {
    bytes.extend(b"|RC5");
    bytes.extend(0_u32.to_le_bytes());
    bytes.extend(0_u32.to_le_bytes());
    bytes.extend((payload.len() as u32).to_le_bytes());
    bytes.extend(payload);
}

#[test]
fn imc3_rc5_scaling_and_time_units_and_multiple_chunks() {
    let mut bytes = imc3_metadata(7);
    rc5(&mut bytes, &1.5_f32.to_le_bytes());
    rc5(&mut bytes, &[2.0_f32.to_le_bytes(), (-3.0_f32).to_le_bytes()].concat());
    let (dataset, reports) = imc3::read_bytes(&bytes).unwrap();
    let channel = &dataset.channels[0];
    assert_eq!(channel.name, "Current impulse");
    assert_eq!(channel.unit, "A");
    assert_eq!(channel.values, vec![2.0, 3.0, -7.0]);
    assert_eq!(channel.x, XAxis::Uniform { dx: 0.00025, x0: 0.002 });
    assert_eq!(channel.source_x_unit, "ms");
    assert_eq!(channel.x_unit, "s");
    assert_eq!(channel.metadata.properties["raw_scale"], "2");
    assert_eq!(reports[0].sample_rate_hz, Some(4000.0));
}

#[test]
fn imc3_rc5_payload_marker_bytes_are_samples() {
    let mut bytes = imc3_metadata(7);
    let payload = [b"|CM1".as_slice(), b"|RC5", b"|CN1", b"|RN1"].concat();
    rc5(&mut bytes, &payload);
    let (dataset, _) = imc3::read_bytes(&bytes).unwrap();
    let expected: Vec<f64> = payload
        .chunks_exact(4)
        .map(|p| f32::from_le_bytes(p.try_into().unwrap()) as f64 * 2.0 - 1.0)
        .collect();
    assert_eq!(dataset.channels[0].values, expected);
}

#[test]
fn imc3_rejects_unknown_dtype_and_truncated_rc5() {
    let mut unknown = imc3_metadata(99);
    rc5(&mut unknown, &1.0_f32.to_le_bytes());
    assert!(imc3::read_bytes(&unknown).unwrap_err().to_string().contains("value type 99"));
    let mut short = imc3_metadata(7);
    rc5(&mut short, &1.0_f32.to_le_bytes());
    short.pop();
    assert!(imc3::read_bytes(&short).unwrap_err().to_string().contains("Truncated IMC3 RC5 payload"));
}

#[test]
fn imc3_rn1_eof_and_ambiguous_second_channel() {
    let mut bytes = imc3_metadata(7);
    bytes.extend(b"|RN1");
    bytes.extend([0.0_f32.to_le_bytes(), 3.0_f32.to_le_bytes()].concat());
    assert_eq!(imc3::read_bytes(&bytes).unwrap().0.channels[0].values, vec![-1.0, 5.0]);
    bytes.extend(b"|CN1second channel");
    assert!(imc3::read_bytes(&bytes).unwrap_err().to_string().contains("Ambiguous"));
}

static COUNTER: AtomicU64 = AtomicU64::new(0);
struct TempHdf5(PathBuf);
impl TempHdf5 {
    fn new() -> Self {
        Self(std::env::temp_dir().join(format!(
            "scientific-suite-hdf5-test-{}-{}.h5",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        )))
    }
}
impl Drop for TempHdf5 {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn channel() -> Channel {
    Channel {
        name: "Stromstoß / µA".into(),
        unit: "A".into(),
        comment: "Messung mit Metadaten".into(),
        values: vec![1.0, f64::NAN, f64::INFINITY],
        x: XAxis::Explicit(vec![0.0, 0.01, 0.021]),
        x_is_time: true,
        x_unit: "s".into(),
        source_x_unit: "ms".into(),
        metadata: Default::default(),
    }
}

#[test]
fn hdf5_compressed_roundtrip_metadata_nan_complex_and_exact_uint64() {
    let path = TempHdf5::new();
    let mut ch = channel();
    ch.metadata.group = 2;
    ch.metadata.trigger_time = Some("2026-12-07T12:00:00Z".into());
    ch.metadata.properties.insert("raw_scale".into(), "0.01".into());
    ch.metadata.complex = Some(ComplexComponent {
        field_type: 4,
        unit: "A".into(),
        values: vec![f64::NEG_INFINITY, 2.0, f64::NAN],
    });
    ch.metadata.exact_integers = Some(ExactIntegers::Unsigned(vec![u64::MAX, 1_u64 << 55, 17]));
    let mut ds = Dataset {
        format: "IMC RAW".into(),
        channels: vec![ch],
        ..Default::default()
    };
    ds.metadata.origin = "Gerät ä".into();
    ds.metadata.single_values.push(SingleValue {
        group: 2,
        name: "Overflow".into(),
        unit: "A".into(),
        value: f64::INFINITY,
        comment: String::new(),
    });
    ds.metadata.properties.insert("author".into(), "Didi".into());
    measurement_hdf5::write_dataset(&ds, &path.0).unwrap();
    let read = measurement_hdf5::read_file(&path.0).unwrap();
    let ch = &read.channels[0];
    assert_eq!(read.metadata.origin, ds.metadata.origin);
    assert_eq!(read.metadata.single_values[0].value, f64::INFINITY);
    assert_eq!(read.metadata.properties, ds.metadata.properties);
    assert_eq!(ch.name, ds.channels[0].name);
    assert!(ch.values[1].is_nan());
    assert_eq!(ch.values[2], f64::INFINITY);
    assert_eq!(ch.x, ds.channels[0].x);
    assert_eq!(ch.metadata.exact_integers, ds.channels[0].metadata.exact_integers);
    assert_eq!(ch.metadata.complex.as_ref().unwrap().values[0], f64::NEG_INFINITY);
    assert!(ch.metadata.complex.as_ref().unwrap().values[2].is_nan());
    let h5 = File::open(&path.0).unwrap();
    assert!(
        h5.dataset("channels/000000/y")
            .unwrap()
            .filters()
            .iter()
            .any(|f| matches!(f, hdf5::filters::Filter::Deflate(6)))
    );
}

fn string_attr(loc: &hdf5::Location, name: &str, value: &str) {
    let value = VarLenUnicode::from_str(value).unwrap();
    loc.new_attr::<VarLenUnicode>().create(name).unwrap().write_scalar(&value).unwrap();
}

#[test]
fn hdf5_reads_hartwich_root_arrays_and_explicit_time() {
    let path = TempHdf5::new();
    {
        let file = File::create(&path.0).unwrap();
        string_attr(&file, "format", "converted_from_famos_imc3_raw");
        let values = file.new_dataset_builder().with_data(&[1_f32, 3., 2.]).create("current").unwrap();
        let time = file.new_dataset_builder().with_data(&[10_f64, 10.1, 10.2]).create("current_time").unwrap();
        string_attr(&values, "Yunit", "A");
        string_attr(&values, "Xunit", "ms");
        string_attr(&time, "description", "time axis for current");
        values.new_attr::<f64>().create("raw_scale").unwrap().write_scalar(&0.5).unwrap();
    }
    let ds = measurement_hdf5::read_file(&path.0).unwrap();
    assert_eq!(ds.channels.len(), 1);
    let channel = &ds.channels[0];
    assert_eq!(channel.values, [1.0, 3.0, 2.0]);
    assert_eq!(channel.unit, "A");
    assert!(channel.x_is_time);
    assert_eq!(channel.x_at(0), 0.01);
    assert_eq!(channel.metadata.properties["raw_scale"], "0.5");
}

#[test]
fn hdf5_reads_fixed_ascii_attributes_and_uniform_axis() {
    let path = TempHdf5::new();
    {
        let file = File::create(&path.0).unwrap();
        string_attr(&file, "format", "converted_from_famos_imc3_raw");
        let values = file.new_dataset_builder().with_data(&[1_i16, 2]).create("voltage").unwrap();
        values
            .new_attr::<FixedAscii<8>>()
            .create("Xunit")
            .unwrap()
            .write_scalar(&FixedAscii::<8>::from_ascii("us").unwrap())
            .unwrap();
        values.new_attr::<f64>().create("Xdelta").unwrap().write_scalar(&2.0).unwrap();
        values.new_attr::<f64>().create("Xoffset").unwrap().write_scalar(&5.0).unwrap();
    }
    let ds = measurement_hdf5::read_file(&path.0).unwrap();
    assert!((ds.channels[0].x_at(0) - 0.000005).abs() < 1e-18);
    assert!((ds.channels[0].dx().unwrap() - 0.000002).abs() < 1e-18);
    assert_eq!(ds.channels[0].metadata.exact_integers, Some(ExactIntegers::Signed(vec![1, 2])));
}

#[test]
fn hdf5_rejects_unsupported_arbitrary_arrays_and_multidimensional_data() {
    let path = TempHdf5::new();
    {
        let file = File::create(&path.0).unwrap();
        file.new_dataset::<f64>().shape([2, 2]).create("image").unwrap();
    }
    assert!(
        measurement_hdf5::read_file(&path.0)
            .unwrap_err()
            .to_string()
            .contains("Unsupported HDF5 layout")
    );
    {
        let file = File::open_rw(&path.0).unwrap();
        string_attr(&file, "format", "converted_from_famos_imc3_raw");
    }
    assert!(measurement_hdf5::read_file(&path.0).unwrap_err().to_string().contains("dimensions"));
}

#[test]
fn hdf5_reads_explicit_channel_groups_with_exact_raw_counts() {
    let path = TempHdf5::new();
    {
        let file = File::create(&path.0).unwrap();
        let group = file.create_group("channels").unwrap().create_group("impulse").unwrap();
        string_attr(&group, "Yunit", "A");
        group.new_dataset_builder().with_data(&[0.01_f64, 0.02]).create("value").unwrap();
        group.new_dataset_builder().with_data(&[u64::MAX - 1, u64::MAX]).create("raw").unwrap();
        let time = group.new_dataset_builder().with_data(&[0.0_f64, 1.0]).create("time").unwrap();
        string_attr(&time, "Xunit", "ms");
    }
    let ds = measurement_hdf5::read_file(&path.0).unwrap();
    assert_eq!(
        ds.channels[0].metadata.exact_integers,
        Some(ExactIntegers::Unsigned(vec![u64::MAX - 1, u64::MAX]))
    );
    assert_eq!(ds.channels[0].unit, "A");
    assert_eq!(ds.channels[0].x_at(1), 0.001);
}

#[test]
fn hdf5_invalid_channel_does_not_truncate_existing_destination() {
    let path = TempHdf5::new();
    std::fs::write(&path.0, b"existing destination").unwrap();
    let mut channel = channel();
    channel.x = XAxis::Explicit(vec![0.0]);
    let ds = Dataset {
        channels: vec![channel],
        ..Default::default()
    };
    assert!(measurement_hdf5::write_dataset(&ds, &path.0).is_err());
    assert_eq!(std::fs::read(&path.0).unwrap(), b"existing destination");
}
