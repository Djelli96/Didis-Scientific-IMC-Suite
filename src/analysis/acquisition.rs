//! Recorded trigger and segment evidence, without inferring synchronized clocks.

use std::path::PathBuf;

use chrono::{DateTime, FixedOffset, SecondsFormat};
use serde::Serialize;

use crate::data::{Channel, Dataset, Segment, XAxis};

#[derive(Debug, Serialize)]
pub struct AcquisitionReview {
    pub schema_version: u32,
    pub source: PathBuf,
    pub format: String,
    pub file_trigger: TriggerStamp,
    /// Reference only for comparing timestamps as stored, not a synchronization proof.
    pub earliest_channel_trigger_utc: Option<String>,
    pub import_warnings: Vec<String>,
    pub channels: Vec<ChannelReview>,
}

#[derive(Debug, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum TriggerStamp {
    Absent,
    Invalid { source: String },
    Recorded { utc: String, offset_from_earliest_s: Option<f64> },
}

impl TriggerStamp {
    fn new(raw: Option<&str>, reference: Option<DateTime<FixedOffset>>) -> Self {
        match raw {
            None => Self::Absent,
            Some(raw) => match DateTime::parse_from_rfc3339(raw) {
                Ok(timestamp) => Self::Recorded {
                    utc: utc_text(timestamp),
                    offset_from_earliest_s: reference.map(|earliest| {
                        let offset = timestamp.signed_duration_since(earliest);
                        offset.num_seconds() as f64 + f64::from(offset.subsec_nanos()) * 1e-9
                    }),
                },
                Err(_) => Self::Invalid { source: raw.into() },
            },
        }
    }

    pub fn is_recorded(&self) -> bool {
        matches!(self, Self::Recorded { .. })
    }
}

fn utc_text(timestamp: DateTime<FixedOffset>) -> String {
    timestamp.to_utc().to_rfc3339_opts(SecondsFormat::AutoSi, true)
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TimeAxis {
    NotTime,
    Empty,
    Uniform,
    ExplicitIncreasing,
    Invalid,
}

#[derive(Debug, Serialize)]
pub struct ChannelReview {
    pub name: String,
    pub samples: usize,
    pub missing_samples: usize,
    pub infinite_samples: usize,
    pub trigger: TriggerStamp,
    pub time_axis: TimeAxis,
    pub observed_range_s: Option<[f64; 2]>,
    pub segments: Vec<SegmentSpan>,
    pub invalid_segments: usize,
    /// Only discontinuities or boundaries with insufficient continuity evidence.
    pub boundaries: Vec<SegmentBoundary>,
}

#[derive(Debug, Serialize)]
pub struct SegmentSpan {
    /// Original segment number as recorded in the source metadata (one-based).
    pub number: usize,
    pub first_sample: usize,
    pub samples: usize,
    pub observed_range_s: Option<[f64; 2]>,
}

#[derive(Debug, Serialize)]
pub struct SegmentBoundary {
    pub left_segment: usize,
    pub right_segment: usize,
    pub last_left_s: Option<f64>,
    pub first_right_s: Option<f64>,
    pub kind: BoundaryKind,
}

#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BoundaryKind {
    TimeGap { estimated_duration_s: f64 },
    IndexGap { unassigned_samples: usize },
    OverlappingIndexes,
    Unknown,
}

/// Inspect recorded values and documented boundaries. An irregular interval
/// within a segment (including timestamped data) is not itself a known gap.
pub fn inspect(dataset: &Dataset) -> AcquisitionReview {
    let earliest = dataset
        .channels
        .iter()
        .filter_map(|channel| channel.metadata.trigger_time.as_deref())
        .filter_map(|raw| DateTime::parse_from_rfc3339(raw).ok())
        .min();
    AcquisitionReview {
        schema_version: 1,
        source: dataset.source.clone(),
        format: dataset.format.clone(),
        file_trigger: TriggerStamp::new(dataset.trigger_time.as_deref(), None),
        earliest_channel_trigger_utc: earliest.map(utc_text),
        import_warnings: dataset.metadata.import_warnings.clone(),
        channels: dataset.channels.iter().map(|channel| review_channel(channel, earliest)).collect(),
    }
}

pub(crate) fn review_channel(channel: &Channel, earliest: Option<DateTime<FixedOffset>>) -> ChannelReview {
    let axis = time_axis(channel);
    let valid_time = matches!(axis, TimeAxis::Uniform | TimeAxis::ExplicitIncreasing);
    let range = |start, last| valid_time.then(|| [channel.x_at(start), channel.x_at(last)]);
    let mut invalid_segments = 0;
    let segments: Vec<_> = channel
        .metadata
        .segments
        .iter()
        .enumerate()
        .filter_map(|(index, segment)| {
            let Some(end) = segment_end(channel, segment) else {
                invalid_segments += 1;
                return None;
            };
            Some(SegmentSpan {
                number: index + 1,
                first_sample: segment.start,
                samples: segment.len,
                observed_range_s: range(segment.start, end - 1),
            })
        })
        .collect();
    let boundaries = segments.windows(2).filter_map(|pair| inspect_boundary(channel, &pair[0], &pair[1])).collect();
    let (missing_samples, infinite_samples) = channel.values.iter().fold((0, 0), |(missing, infinite), value| {
        (missing + usize::from(value.is_nan()), infinite + usize::from(value.is_infinite()))
    });
    ChannelReview {
        name: channel.name.clone(),
        samples: channel.len(),
        missing_samples,
        infinite_samples,
        trigger: TriggerStamp::new(channel.metadata.trigger_time.as_deref(), earliest),
        time_axis: axis,
        observed_range_s: range(0, channel.len().saturating_sub(1)),
        segments,
        invalid_segments,
        boundaries,
    }
}

fn time_axis(channel: &Channel) -> TimeAxis {
    if !channel.x_is_time {
        return TimeAxis::NotTime;
    }
    if channel.is_empty() {
        return TimeAxis::Empty;
    }
    match &channel.x {
        XAxis::Uniform { dx, x0 }
            if dx.is_finite()
                && *dx > 0.0
                && x0.is_finite()
                && channel.x_at(channel.len() - 1).is_finite()
                && (channel.len() == 1 || channel.x_at(0) < channel.x_at(1)) =>
        {
            TimeAxis::Uniform
        }
        XAxis::Explicit(x) if x.len() == channel.len() && x.iter().all(|v| v.is_finite()) && x.windows(2).all(|pair| pair[0] < pair[1]) => {
            TimeAxis::ExplicitIncreasing
        }
        _ => TimeAxis::Invalid,
    }
}

fn segment_end(channel: &Channel, segment: &Segment) -> Option<usize> {
    let end = segment.start.checked_add(segment.len)?;
    (segment.len > 0 && end <= channel.len()).then_some(end)
}

fn inspect_boundary(channel: &Channel, left: &SegmentSpan, right: &SegmentSpan) -> Option<SegmentBoundary> {
    // All spans have already been range-checked. Never compare across a skipped
    // invalid descriptor as if they were adjacent segments.
    let boundary = left.first_sample + left.samples;
    let last_left_s = left.observed_range_s.map(|range| range[1]);
    let first_right_s = right.observed_range_s.map(|range| range[0]);
    let kind = if right.number != left.number + 1 {
        BoundaryKind::Unknown
    } else if right.first_sample < boundary {
        BoundaryKind::OverlappingIndexes
    } else if right.first_sample > boundary {
        BoundaryKind::IndexGap {
            unassigned_samples: right.first_sample - boundary,
        }
    } else if let (Some(before), Some(after)) = (last_left_s, first_right_s) {
        let expected = match channel.x {
            XAxis::Uniform { dx, .. } => Some(dx),
            XAxis::Explicit(_) => {
                let left_step = (left.samples > 1).then(|| before - channel.x_at(boundary - 2));
                let right_step = (right.samples > 1).then(|| channel.x_at(right.first_sample + 1) - after);
                left_step.into_iter().chain(right_step).reduce(f64::max)
            }
        };
        match expected {
            Some(step) if step.is_finite() && step > 0.0 && (after - before).is_finite() => {
                let tolerance = step * 1e-6 + before.abs().max(after.abs()) * f64::EPSILON * 4.0;
                let extra = after - before - step;
                if extra > tolerance {
                    BoundaryKind::TimeGap { estimated_duration_s: extra }
                } else {
                    return None;
                }
            }
            _ => BoundaryKind::Unknown,
        }
    } else {
        BoundaryKind::Unknown
    };
    Some(SegmentBoundary {
        left_segment: left.number,
        right_segment: right.number,
        last_left_s,
        first_right_s,
        kind,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn channel(name: &str, values: Vec<f64>, times: Vec<f64>) -> Channel {
        Channel {
            name: name.into(),
            unit: "V".into(),
            comment: String::new(),
            values,
            x: XAxis::Explicit(times),
            x_is_time: true,
            x_unit: "s".into(),
            source_x_unit: "s".into(),
            metadata: Default::default(),
        }
    }

    #[test]
    fn keeps_file_trigger_separate_and_compares_only_recorded_channel_times() {
        let mut later = channel("later", vec![1.0], vec![0.0]);
        later.metadata.trigger_time = Some("2026-01-01T01:00:00.002+01:00".into());
        let mut first = channel("first", vec![1.0], vec![0.0]);
        first.metadata.trigger_time = Some("2026-01-01T00:00:00Z".into());
        let missing = channel("missing", vec![1.0], vec![0.0]);
        let mut invalid = channel("invalid", vec![1.0], vec![0.0]);
        invalid.metadata.trigger_time = Some("not a timestamp".into());
        let report = inspect(&Dataset {
            trigger_time: Some("2025-01-01T00:00:00Z".into()),
            channels: vec![later, first, missing, invalid],
            ..Default::default()
        });
        assert!(matches!(
            report.file_trigger,
            TriggerStamp::Recorded {
                offset_from_earliest_s: None,
                ..
            }
        ));
        assert_eq!(report.earliest_channel_trigger_utc.as_deref(), Some("2026-01-01T00:00:00Z"));
        assert!(matches!(report.channels[0].trigger, TriggerStamp::Recorded { offset_from_earliest_s: Some(offset), .. } if (offset - 0.002).abs() < 1e-12));
        assert!(matches!(report.channels[2].trigger, TriggerStamp::Absent));
        assert!(matches!(report.channels[3].trigger, TriggerStamp::Invalid { .. }));
    }

    #[test]
    fn identifies_mapped_segment_gap_and_counts_nonfinite_measurements() {
        let mut input = channel("gap", vec![1.0, f64::NAN, f64::INFINITY, 4.0], vec![-0.001, 0.0, 0.004, 0.005]);
        input.metadata.segments = vec![
            Segment {
                start: 0,
                len: 2,
                ..Default::default()
            },
            Segment {
                start: 2,
                len: 2,
                ..Default::default()
            },
        ];
        let report = inspect(&Dataset {
            channels: vec![input],
            ..Default::default()
        });
        let result = &report.channels[0];
        assert_eq!(result.time_axis, TimeAxis::ExplicitIncreasing);
        assert_eq!(result.observed_range_s, Some([-0.001, 0.005]));
        assert_eq!(result.segments[0].observed_range_s, Some([-0.001, 0.0]));
        assert_eq!((result.missing_samples, result.infinite_samples), (1, 1));
        assert!(matches!(result.boundaries[0].kind, BoundaryKind::TimeGap { estimated_duration_s } if (estimated_duration_s - 0.003).abs() < 1e-12));
        assert!(serde_json::to_string(&report).is_ok());
    }

    #[test]
    fn irregular_time_without_metadata_is_not_a_gap_and_xy_is_not_a_bad_clock() {
        let irregular = channel("irregular", vec![1.0, 2.0, 3.0], vec![0.0, 0.001, 10.0]);
        let mut xy = channel("XY", vec![1.0, 2.0, 3.0], vec![0.0, 1.0, 0.0]);
        let invalid_time = xy.clone();
        xy.x_is_time = false;
        let mut invalid_segment = irregular.clone();
        invalid_segment.metadata.segments.push(Segment {
            start: usize::MAX,
            len: 2,
            ..Default::default()
        });
        let report = inspect(&Dataset {
            channels: vec![irregular, xy, invalid_time, invalid_segment],
            ..Default::default()
        });
        assert!(report.channels[0].boundaries.is_empty());
        assert_eq!(report.channels[1].time_axis, TimeAxis::NotTime);
        assert_eq!(report.channels[2].time_axis, TimeAxis::Invalid);
        assert_eq!(report.channels[3].invalid_segments, 1);
    }

    #[test]
    fn adjacent_sampled_segments_are_quiet_but_isolated_single_samples_are_unverifiable() {
        let mut contiguous = channel("contiguous", vec![1.0; 4], vec![0.0, 0.1, 0.2, 0.3]);
        contiguous.metadata.segments = vec![
            Segment {
                start: 0,
                len: 2,
                ..Default::default()
            },
            Segment {
                start: 2,
                len: 2,
                ..Default::default()
            },
        ];
        let mut unverifiable = channel("unknown", vec![1.0; 2], vec![0.0, 0.1]);
        unverifiable.metadata.segments = vec![
            Segment {
                start: 0,
                len: 1,
                ..Default::default()
            },
            Segment {
                start: 1,
                len: 1,
                ..Default::default()
            },
        ];
        let result = inspect(&Dataset {
            channels: vec![contiguous, unverifiable],
            ..Default::default()
        });
        assert!(result.channels[0].boundaries.is_empty());
        assert!(matches!(result.channels[1].boundaries[0].kind, BoundaryKind::Unknown));
    }
}
