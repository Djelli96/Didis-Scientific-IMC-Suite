//! Lossless metadata shared by IMC2, IMC3, JSON and HDF5.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct DatasetMetadata {
    pub origin: String,
    pub codepage: String,
    pub language: String,
    pub groups: BTreeMap<i64, GroupInfo>,
    pub texts: Vec<NamedText>,
    pub single_values: Vec<SingleValue>,
    /// Recoverable import problems, separate from informational notes.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub import_warnings: Vec<String>,
    /// Supplemental keys are preserved for inspection, not interpreted as samples.
    pub properties: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct GroupInfo {
    pub name: String,
    pub comment: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct NamedText {
    pub group: i64,
    pub name: String,
    pub text: String,
    pub comment: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SingleValue {
    pub group: i64,
    pub name: String,
    pub unit: String,
    #[serde(with = "scalar")]
    pub value: f64,
    pub comment: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ChannelMetadata {
    pub group: i64,
    /// UTC ISO 8601 trigger, before the relative X coordinate is added.
    pub trigger_time: Option<String>,
    pub properties: BTreeMap<String, String>,
    pub segments: Vec<Segment>,
    /// The primary values and this second component retain the original representation.
    pub complex: Option<ComplexComponent>,
    /// Exact 64-bit ADC counts; physical analysis continues to use f64.
    pub exact_integers: Option<ExactIntegers>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub derivation: Option<Derivation>,
}

/// Describes how an output channel was produced. Inputs use their names in
/// the source dataset; these are not globally unique identifiers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Derivation {
    pub suite_version: String,
    pub inputs: Vec<String>,
    #[serde(flatten)]
    pub operation: DerivationOperation,
}

impl Derivation {
    pub fn new(inputs: Vec<String>, operation: DerivationOperation) -> Self {
        Self {
            suite_version: crate::APP_VERSION.into(),
            inputs,
            operation,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case")]
pub enum DerivationOperation {
    Filter {
        spec: crate::dsp::filter::FilterSpec,
        #[serde(with = "scalar")]
        sample_rate_hz: f64,
    },
    Formula {
        expression: String,
    },
    Velocity {
        #[serde(with = "scalar")]
        lower_hz: f64,
        #[serde(with = "scalar")]
        upper_hz: f64,
        #[serde(with = "scalar")]
        sample_rate_hz: f64,
    },
    Tachometer {
        #[serde(with = "scalar")]
        pulses_per_revolution: f64,
        #[serde(with = "scalar")]
        sample_rate_hz: f64,
    },
    Resample {
        #[serde(with = "scalar")]
        sample_rate_hz: f64,
        max_gap_s: Option<f64>,
        antialias_cutoff_hz: Option<f64>,
        aligned_to_reference: bool,
        assumed_shared_clock: bool,
    },
    Segment {
        index: usize,
        first_sample: usize,
        samples: usize,
    },
    ComplexComponent {
        field_type: i64,
    },
}

impl ChannelMetadata {
    /// Keep the acquisition clock when deriving physical values. ADC calibration,
    /// exact counts and complex components describe the source values and cannot
    /// be reused. Segment indexes are valid only when the sample axis is unchanged.
    pub fn for_derived_channel(&self, same_axis: bool) -> Self {
        Self {
            group: self.group,
            trigger_time: self.trigger_time.clone(),
            segments: if same_axis { self.segments.clone() } else { Vec::new() },
            ..Default::default()
        }
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Segment {
    pub start: usize,
    pub len: usize,
    pub x0: f64,
    pub add_time: f64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ComplexComponent {
    /// IMC field types 4 (real/imag), 5 (magnitude/phase), 6 (dB/phase).
    pub field_type: i64,
    pub unit: String,
    #[serde(with = "samples")]
    pub values: Vec<f64>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ExactIntegers {
    Unsigned(Vec<u64>),
    Signed(Vec<i64>),
}

/// JSON uses null for NaN and explicit strings for the two infinities.
pub mod scalar {
    use serde::{Deserialize, Deserializer, Serializer, de::Error};
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Stored {
        Number(f64),
        Special(String),
        Missing(()),
    }
    pub fn serialize<S: Serializer>(value: &f64, s: S) -> Result<S::Ok, S::Error> {
        if value.is_nan() {
            s.serialize_none()
        } else if *value == f64::INFINITY {
            s.serialize_str("Infinity")
        } else if *value == f64::NEG_INFINITY {
            s.serialize_str("-Infinity")
        } else {
            s.serialize_f64(*value)
        }
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<f64, D::Error> {
        match Stored::deserialize(d)? {
            Stored::Number(v) => Ok(v),
            Stored::Missing(()) => Ok(f64::NAN),
            Stored::Special(v) => match v.as_str() {
                "Infinity" => Ok(f64::INFINITY),
                "-Infinity" => Ok(f64::NEG_INFINITY),
                "NaN" => Ok(f64::NAN),
                _ => Err(D::Error::custom("Invalid special float")),
            },
        }
    }
    pub struct Float(pub f64);
    impl serde::Serialize for Float {
        fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
            serialize(&self.0, s)
        }
    }
    impl<'de> Deserialize<'de> for Float {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            deserialize(d).map(Self)
        }
    }
}
pub mod samples {
    use serde::{Deserialize, Deserializer, Serializer, ser::SerializeSeq};
    pub fn serialize<S: Serializer>(values: &[f64], s: S) -> Result<S::Ok, S::Error> {
        let mut seq = s.serialize_seq(Some(values.len()))?;
        for v in values {
            seq.serialize_element(&super::scalar::Float(*v))?;
        }
        seq.end()
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<f64>, D::Error> {
        Ok(Vec::<super::scalar::Float>::deserialize(d)?.into_iter().map(|v| v.0).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn derived_values_keep_the_clock_but_never_reuse_adc_or_complex_values() {
        let mut source = ChannelMetadata {
            group: 7,
            trigger_time: Some("2026-12-07T10:00:00Z".into()),
            ..Default::default()
        };
        source.segments.push(Segment {
            start: 0,
            len: 2,
            x0: 1.0,
            add_time: 0.25,
        });
        source.properties.insert("factor".into(), "1000".into());
        source.exact_integers = Some(ExactIntegers::Unsigned(vec![1, 2]));
        source.complex = Some(ComplexComponent {
            field_type: 4,
            unit: "A".into(),
            values: vec![3.0, 4.0],
        });
        let same = source.for_derived_channel(true);
        assert_eq!(same.group, 7);
        assert_eq!(same.trigger_time, source.trigger_time);
        assert_eq!(same.segments.len(), 1);
        assert!(same.properties.is_empty() && same.exact_integers.is_none() && same.complex.is_none());
        let changed = source.for_derived_channel(false);
        assert_eq!(changed.trigger_time, source.trigger_time);
        assert!(changed.segments.is_empty());
    }
}
