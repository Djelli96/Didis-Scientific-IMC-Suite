use std::{
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
};

use scientific_suite::{
    data::{Channel, ComplexComponent, Dataset, ExactIntegers, GroupInfo, NamedText, Segment, SingleValue, XAxis},
    io::{
        export::{self, ExportOptions},
        imc, raw_export,
    },
};

struct TempDir(PathBuf);
impl TempDir {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let value = Self(std::env::temp_dir().join(format!(
            "suite-exports-{}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        )));
        std::fs::create_dir(&value.0).unwrap();
        value
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn channel() -> Channel {
    Channel {
        name: "Strom, \"Spitze\"\noben".into(),
        unit: "A".into(),
        comment: "Messung über Shunt".into(),
        values: vec![1.0, 27.5, -2.0],
        x: XAxis::Uniform { dx: 0.000001, x0: -0.000001 },
        x_is_time: true,
        x_unit: "s".into(),
        source_x_unit: "µs".into(),
        metadata: Default::default(),
    }
}
fn dataset() -> Dataset {
    Dataset {
        source: "pulse.raw".into(),
        channels: vec![channel()],
        trigger_time: Some("2026-12-07T10:30:15.250000000Z".into()),
        ..Default::default()
    }
}

#[test]
fn delimited_quotes_names_and_keeps_each_channels_own_axis() {
    let mut ds = dataset();
    let mut second = channel();
    second.name = "slow".into();
    second.values = vec![2.0];
    second.x = XAxis::Uniform { dx: 1.0, x0: 12.0 };
    ds.channels.push(second);
    let mut output = Vec::new();
    export::write_delimited(&ds, &mut output, &ExportOptions::default()).unwrap();
    let output = String::from_utf8(output).unwrap();
    assert!(output.starts_with("\"Strom, \"\"Spitze\"\"\noben: X [s]\",\"Strom, \"\"Spitze\"\"\noben [A]\",slow: X [s],slow [A]\r\n"));
    assert!(output.contains("-0.000001,1,12,2\r\n0,27.5,,\r\n0.000001,-2,,\r\n"));
}

#[test]
fn absolute_timestamps_preserve_microsecond_current_pulses() {
    assert!(
        export::write_delimited(
            &dataset(),
            &mut Vec::new(),
            &ExportOptions {
                absolute_time: true,
                zero_x_offset: true,
                ..Default::default()
            }
        )
        .is_err()
    );
    let mut output = Vec::new();
    export::write_delimited(
        &dataset(),
        &mut output,
        &ExportOptions {
            absolute_time: true,
            ..Default::default()
        },
    )
    .unwrap();
    let output = String::from_utf8(output).unwrap();
    assert!(output.contains("2026-12-07T10:30:15.249999000Z,1"));
    assert!(output.contains("2026-12-07T10:30:15.250000000Z,27.5"));
    let mut ds = dataset();
    ds.trigger_time = None;
    assert!(
        export::write_delimited(
            &ds,
            &mut Vec::new(),
            &ExportOptions {
                absolute_time: true,
                ..Default::default()
            }
        )
        .is_err()
    );
}

#[test]
fn json_preserves_nan_complex_exact_counts_and_metadata() {
    let temp = TempDir::new();
    let path = temp.0.join("roundtrip.json");
    let mut ds = dataset();
    ds.channels[0].values[1] = f64::NAN;
    ds.channels[0].metadata.exact_integers = Some(ExactIntegers::Unsigned(vec![u64::MAX, 1, 0]));
    ds.channels[0].metadata.complex = Some(ComplexComponent {
        field_type: 4,
        unit: "A".into(),
        values: vec![0.0, f64::NAN, 1.0],
    });
    ds.metadata.texts.push(NamedText {
        name: "Bemerkung".into(),
        text: "日本語 – µs".into(),
        ..Default::default()
    });
    export::write_dataset(&ds, &path, &ExportOptions::default()).unwrap();
    let json = std::fs::read_to_string(&path).unwrap();
    assert!(json.contains("18446744073709551615"));
    assert!(json.contains("null"));
    let restored = export::read_json(&path).unwrap();
    assert!(restored.channels[0].values[1].is_nan());
    assert!(restored.channels[0].metadata.complex.as_ref().unwrap().values[1].is_nan());
    assert_eq!(restored.channels[0].metadata.exact_integers, ds.channels[0].metadata.exact_integers);
    assert_eq!(restored.metadata.texts[0].text, "日本語 – µs");
    let listing = export::metadata_json(&restored).to_string();
    assert!(!listing.contains("18446744073709551615"));
    assert!(!listing.contains("\"values\""));
}

#[test]
fn raw_roundtrip_preserves_physical_values_time_metadata_and_unicode() {
    let mut ds = dataset();
    ds.channels[0].name = "Strom, 日本語 µs".into();
    ds.channels[0].metadata.group = 2;
    ds.metadata.groups.insert(
        2,
        GroupInfo {
            name: "Prüfstand".into(),
            comment: "Motor 2".into(),
        },
    );
    ds.metadata.texts.push(NamedText {
        group: 2,
        name: "Aufbau".into(),
        text: "Shunt, 10 mΩ".into(),
        comment: "Kalibriert".into(),
    });
    ds.metadata.single_values.push(SingleValue {
        group: 2,
        name: "Temperatur".into(),
        value: 21.25,
        unit: "°C".into(),
        comment: "Umgebung".into(),
    });
    let bytes = raw_export::encode_dataset(&ds).unwrap();
    let (restored, reports) = imc::read_bytes(&bytes).unwrap();
    assert_eq!(restored.channels[0].name, ds.channels[0].name);
    assert_eq!(restored.channels[0].values, ds.channels[0].values);
    assert_eq!(restored.channels[0].x_values(), ds.channels[0].x_values());
    assert!(!reports[0].scaled);
    assert_eq!(restored.metadata.groups.keys().copied().collect::<Vec<_>>(), [1]);
    assert_eq!(restored.channels[0].metadata.group, 1);
    assert_eq!(restored.metadata.texts[0].group, 1);
    assert_eq!(restored.metadata.single_values[0].group, 1);
    assert_eq!(restored.metadata.groups[&restored.channels[0].metadata.group].comment, "Motor 2");
    assert_eq!(restored.metadata.texts[0].text, "Shunt, 10 mΩ");
    assert_eq!(restored.metadata.single_values[0].value, 21.25);
    assert!(restored.channels[0].metadata.trigger_time.is_some());
}

#[test]
fn raw_roundtrip_retains_complex_and_exact_uint64() {
    let mut ds = dataset();
    let counts = vec![0, (1u64 << 53) + 1, u64::MAX];
    ds.channels[0].values = counts.iter().map(|v| *v as f64).collect();
    ds.channels[0].metadata.exact_integers = Some(ExactIntegers::Unsigned(counts));
    ds.channels[0].metadata.complex = Some(ComplexComponent {
        field_type: 4,
        unit: "A".into(),
        values: vec![1.0, 2.0, -3.0],
    });
    let bytes = raw_export::encode_dataset(&ds).unwrap();
    assert_eq!(imc::parse::parse_structure(&bytes).unwrap().groups[0].cg.unwrap().dimension, 2);
    let (restored, _) = imc::read_bytes(&bytes).unwrap();
    assert_eq!(restored.channels[0].metadata.exact_integers, ds.channels[0].metadata.exact_integers);
    assert_eq!(restored.channels[0].metadata.complex.as_ref().unwrap().values, [1.0, 2.0, -3.0]);
}

#[test]
fn raw_roundtrip_retains_independent_xy_and_acquisition_gaps() {
    let mut ds = dataset();
    ds.channels[0].x = XAxis::Explicit(vec![0.0, 0.002, 0.009]);
    let (restored, _) = imc::read_bytes(&raw_export::encode_dataset(&ds).unwrap()).unwrap();
    assert_eq!(restored.channels[0].x_values(), [0.0, 0.002, 0.009]);
    ds.channels[0].x = XAxis::Explicit(vec![0.0, 0.001, 2.0]);
    ds.channels[0].metadata.segments = vec![
        Segment {
            start: 0,
            len: 2,
            x0: 0.0,
            add_time: 0.0,
        },
        Segment {
            start: 2,
            len: 1,
            x0: 0.0,
            add_time: 2.0,
        },
    ];
    let (restored, _) = imc::read_bytes(&raw_export::encode_dataset(&ds).unwrap()).unwrap();
    assert_eq!(restored.channels[0].x_values(), [0.0, 0.001, 2.0]);
    assert_eq!(restored.channels[0].metadata.segments.len(), 2);
}

#[test]
fn raw_add_time_is_applied_once_and_stale_segments_fail_before_writing() {
    let mut ds = dataset();
    ds.channels[0].metadata.segments = vec![Segment {
        start: 0,
        len: 3,
        x0: -0.000001,
        add_time: 3.5,
    }];
    let (restored, _) = imc::read_bytes(&raw_export::encode_dataset(&ds).unwrap()).unwrap();
    let trigger = restored.channels[0].metadata.trigger_time.as_ref().unwrap();
    assert_eq!(
        chrono::DateTime::parse_from_rfc3339(trigger).unwrap(),
        chrono::DateTime::parse_from_rfc3339(ds.trigger_time.as_ref().unwrap()).unwrap()
    );
    assert_eq!(restored.channels[0].x_values(), ds.channels[0].x_values());
    ds.channels[0].metadata.segments[0].x0 = 5.0;
    assert!(raw_export::encode_dataset(&ds).unwrap_err().to_string().contains("segment metadata"));
}

#[test]
fn combine_keeps_different_trigger_clocks_and_remaps_groups() {
    let mut a = dataset();
    a.source = "left.raw".into();
    a.metadata.groups.insert(
        0,
        GroupInfo {
            name: "Group".into(),
            ..Default::default()
        },
    );
    let mut b = a.clone();
    b.source = "right.raw".into();
    b.trigger_time = Some("2026-12-08T10:30:00Z".into());
    let combined = export::combine_datasets(&[a.clone(), b.clone()]).unwrap();
    assert_eq!(combined.channels[0].name, format!("left: {}", a.channels[0].name));
    assert_ne!(combined.channels[0].metadata.group, combined.channels[1].metadata.group);
    assert_eq!(combined.channels[0].metadata.trigger_time, a.trigger_time);
    assert_eq!(combined.channels[1].metadata.trigger_time, b.trigger_time);
    assert_eq!(combined.channels[0].values, a.channels[0].values);
}

#[test]
fn cli_batch_filters_inputs_lists_metadata_and_protects_existing_files() {
    let temp = TempDir::new();
    let input = temp.0.join("pulse.raw");
    let out = temp.0.join("out");
    raw_export::write_dataset(&dataset(), &input).unwrap();
    let cli = env!("CARGO_BIN_EXE_imc_convert");
    let first = Command::new(cli)
        .args([input.to_str().unwrap(), "--output", out.to_str().unwrap(), "--format", "json"])
        .output()
        .unwrap();
    assert!(first.status.success(), "{}", String::from_utf8_lossy(&first.stderr));
    assert!(out.join("pulse.json").exists());
    let second = Command::new(cli)
        .args([input.to_str().unwrap(), "--output", out.to_str().unwrap(), "--format", "json"])
        .output()
        .unwrap();
    assert!(!second.status.success());
    let recursive = Command::new(cli)
        .args([
            temp.0.to_str().unwrap(),
            "--recursive",
            "--output",
            out.to_str().unwrap(),
            "--format",
            "json",
            "--overwrite",
        ])
        .output()
        .unwrap();
    assert!(recursive.status.success(), "{}", String::from_utf8_lossy(&recursive.stderr));
    let listing = Command::new(cli)
        .args([temp.0.to_str().unwrap(), "--pattern", "*.raw", "--list"])
        .output()
        .unwrap();
    assert!(listing.status.success(), "{}", String::from_utf8_lossy(&listing.stderr));
    let parsed: serde_json::Value = serde_json::from_slice(&listing.stdout).unwrap();
    assert_eq!(parsed.as_array().unwrap().len(), 1);
    assert_eq!(parsed[0]["channels"][0]["samples"], 3);
    let original = std::fs::read(&input).unwrap();
    let overwrite = Command::new(cli)
        .args([input.to_str().unwrap(), "--output", temp.0.to_str().unwrap(), "--format", "raw", "--overwrite"])
        .output()
        .unwrap();
    assert!(!overwrite.status.success());
    assert_eq!(std::fs::read(&input).unwrap(), original);
}
