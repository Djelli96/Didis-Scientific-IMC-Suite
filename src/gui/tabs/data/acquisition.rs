use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, OnceLock, Weak},
};

use eframe::egui;
use egui_plot::{Line, Plot, Points, VLine};

use crate::{
    analysis::acquisition::{self, AcquisitionReview, BoundaryKind, ChannelReview, SegmentSpan, TimeAxis, TriggerStamp},
    data::Dataset,
    locale::Language,
    report::fmt_num,
};

#[derive(Clone)]
struct ReviewJob {
    dataset: Weak<Dataset>,
    outcome: Arc<OnceLock<Result<AcquisitionReview, String>>>,
}

pub(super) fn show(ui: &mut egui::Ui, dataset: &Arc<Dataset>) {
    egui::CollapsingHeader::new(tr!("Trigger und Aufnahmequalität", "Trigger and acquisition quality")).show(ui, |ui| {
        let id = ui.make_persistent_id("acquisition-review");
        let ctx = ui.ctx();
        let source = Arc::downgrade(dataset);
        let previous = ctx.data_mut(|memory| memory.get_temp::<ReviewJob>(id));
        let job = match previous {
            Some(job) if job.dataset.ptr_eq(&source) => job,
            Some(job) if job.outcome.get().is_none() => {
                calculating(ui);
                return;
            }
            _ => {
                let job = ReviewJob {
                    dataset: source,
                    outcome: Arc::new(OnceLock::new()),
                };
                let (dataset, outcome, ctx_on_finish) = (dataset.clone(), job.outcome.clone(), ctx.clone());
                let language = Language::current();
                if let Err(error) = std::thread::Builder::new().name("acquisition-review".into()).spawn(move || {
                    language.set();
                    let _ = outcome.set(inspect_caught(|| acquisition::inspect(&dataset)));
                    ctx_on_finish.request_repaint();
                }) {
                    let _ = job.outcome.set(Err(tr_fmt!(
                        "Aufnahmeprüfung konnte nicht gestartet werden: {error}",
                        "Could not start acquisition review: {error}"
                    )));
                }
                ctx.data_mut(|memory| memory.insert_temp(id, job.clone()));
                job
            }
        };
        match job.outcome.get() {
            Some(Ok(report)) => show_review(ui, id, report),
            Some(Err(error)) => {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            None => calculating(ui),
        }
    });
}

fn inspect_caught(inspect: impl FnOnce() -> AcquisitionReview) -> Result<AcquisitionReview, String> {
    catch_unwind(AssertUnwindSafe(inspect)).map_err(|panic| {
        let detail = panic
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| panic.downcast_ref::<&str>().copied())
            .unwrap_or(tr!("unbekannte Ursache", "unknown cause"));
        tr_fmt!("Aufnahmeprüfung fehlgeschlagen: {detail}", "Acquisition review failed: {detail}")
    })
}

fn calculating(ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        ui.spinner();
        ui.label(tr!("Aufnahme wird geprüft …", "Checking the recording …"));
    });
}

fn show_review(ui: &mut egui::Ui, id: egui::Id, report: &AcquisitionReview) {
    ui.horizontal_wrapped(|ui| {
        ui.label(tr!("Datei-Trigger:", "File trigger:"));
        show_timestamp(ui, &report.file_trigger);
        if ui.button(tr!("Prüfdaten als JSON kopieren", "Copy acquisition review as JSON")).clicked() {
            match serde_json::to_string_pretty(report) {
                Ok(json) => ui.ctx().copy_text(json),
                Err(error) => {
                    ui.colored_label(ui.visuals().error_fg_color, error.to_string());
                }
            }
        }
    });
    ui.weak(tr!(
        "Kanaltrigger werden nicht aus dem Dateiwert ergänzt. Zeitstempel allein bestätigen keine Gerätesynchronisation.",
        "Channel triggers are not filled from the file value. Timestamps alone do not verify device synchronization."
    ));
    if !report.import_warnings.is_empty() {
        egui::CollapsingHeader::new(tr_fmt!("{} Importwarnungen", "{} import warnings", report.import_warnings.len())).show(ui, |ui| {
            for warning in &report.import_warnings {
                ui.colored_label(ui.visuals().warn_fg_color, warning);
            }
        });
    }
    if report.channels.is_empty() {
        ui.label(tr!("Keine Kanäle in der Aufnahme.", "No channels in the recording."));
        return;
    }
    let choice_id = id.with("channel");
    let mut selected = ui.ctx().data_mut(|memory| memory.get_temp::<usize>(choice_id)).unwrap_or(0);
    selected = selected.min(report.channels.len() - 1);
    egui::ComboBox::from_id_salt(choice_id)
        .selected_text(&report.channels[selected].name)
        .show_ui(ui, |ui| {
            for (index, channel) in report.channels.iter().enumerate() {
                ui.selectable_value(&mut selected, index, &channel.name);
            }
        });
    show_trigger_comparison(ui, id, report, &mut selected);
    ui.ctx().data_mut(|memory| memory.insert_temp(choice_id, selected));
    show_channel(ui, id.with(selected), &report.channels[selected]);
}

fn show_trigger_comparison(ui: &mut egui::Ui, id: egui::Id, report: &AcquisitionReview, selected: &mut usize) {
    let Some(earliest) = &report.earliest_channel_trigger_utc else { return };
    egui::CollapsingHeader::new(tr!("Kanaltrigger vergleichen", "Compare channel triggers")).show(ui, |ui| {
        const PLOT_TRIGGERS: usize = 64;
        let mut events: Vec<_> = report
            .channels
            .iter()
            .enumerate()
            .filter_map(|(index, channel)| match &channel.trigger {
                TriggerStamp::Recorded {
                    utc,
                    offset_from_earliest_s: Some(offset),
                } => Some((index, utc, *offset)),
                _ => None,
            })
            .collect();
        events.sort_by(|left, right| left.2.total_cmp(&right.2).then(left.0.cmp(&right.0)));
        ui.weak(tr_fmt!(
            "Zeitnullpunkt: {earliest}. Angezeigt werden die gespeicherten Zeitpunkte, keine überprüften Synchronisationsdaten.",
            "Time origin: {earliest}. This compares stored timestamps, not verified clock synchronization."
        ));
        let selected_color = ui.visuals().selection.stroke.color;
        Plot::new(id.with("trigger-comparison"))
            .height(105.0)
            .show_axes([true, false])
            .show_grid([true, false])
            .x_axis_label(tr!("Zeit seit frühestem Kanaltrigger (s)", "Time since earliest channel trigger (s)"))
            .show(ui, |plot| {
                for &(index, _, offset) in events.iter().take(PLOT_TRIGGERS) {
                    let mut line = VLine::new(&report.channels[index].name, offset);
                    if index == *selected {
                        line = line.color(selected_color).width(2.0);
                    }
                    plot.vline(line);
                }
            });
        if events.len() > PLOT_TRIGGERS {
            ui.weak(tr_fmt!(
                "Kurve: erste {PLOT_TRIGGERS} Trigger. Die Liste enthält alle dokumentierten Kanaltrigger.",
                "Timeline shows the first {PLOT_TRIGGERS} triggers. The list includes every recorded channel trigger."
            ));
        }
        egui::ScrollArea::vertical()
            .id_salt(id.with("trigger-comparison-rows"))
            .max_height(155.0)
            .show_rows(ui, ui.text_style_height(&egui::TextStyle::Body), events.len(), |ui, rows| {
                for &(index, utc, offset) in &events[rows] {
                    ui.selectable_value(selected, index, format!("{} · {utc} · {}", report.channels[index].name, seconds(offset)));
                }
            });
    });
}

fn show_timestamp(ui: &mut egui::Ui, timestamp: &TriggerStamp) {
    match timestamp {
        TriggerStamp::Absent => ui.weak(tr!("nicht aufgezeichnet", "not recorded")),
        TriggerStamp::Invalid { source } => ui
            .colored_label(ui.visuals().warn_fg_color, tr!("ungültiger Zeitstempel", "invalid timestamp"))
            .on_hover_text(source),
        TriggerStamp::Recorded { utc, .. } => ui.monospace(utc),
    };
}

fn show_channel(ui: &mut egui::Ui, id: egui::Id, channel: &ChannelReview) {
    ui.horizontal_wrapped(|ui| {
        ui.label(tr!("Kanaltrigger:", "Channel trigger:"));
        show_timestamp(ui, &channel.trigger);
        if let TriggerStamp::Recorded {
            offset_from_earliest_s: Some(offset),
            ..
        } = &channel.trigger
        {
            ui.weak(tr_fmt!(
                "{} relativ zum frühesten dokumentierten Kanaltrigger",
                "{} from the earliest recorded channel trigger",
                seconds(*offset)
            ));
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.label(tr_fmt!("{} Messwerte", "{} samples", channel.samples));
        let label = tr_fmt!(
            "{} fehlend (NaN) · {} unendlich",
            "{} missing (NaN) · {} infinite",
            channel.missing_samples,
            channel.infinite_samples
        );
        if channel.missing_samples > 0 || channel.infinite_samples > 0 {
            ui.colored_label(ui.visuals().warn_fg_color, label);
        } else {
            ui.weak(label);
        }
        let axis = match channel.time_axis {
            TimeAxis::NotTime => tr!("Keine Zeitachse (z. B. XY)", "No time axis (e.g. XY)"),
            TimeAxis::Empty => tr!("Keine Messwerte", "No samples"),
            TimeAxis::Uniform => tr!("Äquidistante Zeitachse", "Uniform time axis"),
            TimeAxis::ExplicitIncreasing => tr!("Explizite, aufsteigende Zeitachse", "Explicit, increasing time axis"),
            TimeAxis::Invalid => tr!("Ungültige oder nicht aufsteigende Zeitachse", "Invalid or non-increasing time axis"),
        };
        if channel.time_axis == TimeAxis::Invalid {
            ui.colored_label(ui.visuals().warn_fg_color, axis);
        } else {
            ui.weak(axis);
        }
    });

    if channel.invalid_segments > 0 {
        ui.colored_label(
            ui.visuals().warn_fg_color,
            tr_fmt!(
                "{} ungültige Segmentbereiche wurden ausgelassen.",
                "{} invalid segment ranges were skipped.",
                channel.invalid_segments
            ),
        );
    }
    if channel.segments.is_empty() {
        ui.weak(tr!("Keine dokumentierten Aufnahmesegmente.", "No documented acquisition segments."));
    }
    if channel.observed_range_s.is_some() {
        show_timeline(ui, id, channel);
    }
    if !channel.segments.is_empty() {
        egui::CollapsingHeader::new(tr_fmt!(
            "{} dokumentierte Aufnahmesegmente",
            "{} documented acquisition segments",
            channel.segments.len()
        ))
        .show(ui, |ui| {
            egui::ScrollArea::vertical().id_salt(id.with("segments")).max_height(170.0).show_rows(
                ui,
                ui.text_style_height(&egui::TextStyle::Body),
                channel.segments.len(),
                |ui, rows| {
                    for segment in &channel.segments[rows] {
                        let time = segment
                            .observed_range_s
                            .map_or_else(|| "—".into(), |[first, last]| format!("{} … {}", seconds(first), seconds(last)));
                        ui.label(tr_fmt!(
                            "Segment {} · {} Werte ab Index {} · {}",
                            "Segment {} · {} samples from index {} · {}",
                            segment.number,
                            segment.samples,
                            segment.first_sample,
                            time
                        ));
                    }
                },
            );
        });
    }

    let warnings = &channel.boundaries;
    if !warnings.is_empty() {
        egui::CollapsingHeader::new(tr_fmt!("{} auffällige Segmentgrenzen", "{} noteworthy segment boundaries", warnings.len()))
            .default_open(true)
            .show(ui, |ui| {
                egui::ScrollArea::vertical().id_salt(id.with("segment-warnings")).max_height(165.0).show_rows(
                    ui,
                    ui.text_style_height(&egui::TextStyle::Body),
                    warnings.len(),
                    |ui, rows| {
                        for boundary in &warnings[rows] {
                            let explanation = match boundary.kind {
                                BoundaryKind::TimeGap { estimated_duration_s } => tr_fmt!("Zeitlücke (~{})", "Time gap (~{})", seconds(estimated_duration_s)),
                                BoundaryKind::IndexGap { unassigned_samples } => tr_fmt!(
                                    "{unassigned_samples} Werte ohne Zuordnung zu den benachbarten Segmenten",
                                    "{unassigned_samples} samples not assigned to the adjacent segments"
                                ),
                                BoundaryKind::OverlappingIndexes => tr!("Überlappende Samplebereiche", "Overlapping sample ranges").into(),
                                BoundaryKind::Unknown => tr!("Kontinuität nicht nachweisbar", "Continuity cannot be verified").into(),
                            };
                            ui.colored_label(
                                ui.visuals().warn_fg_color,
                                format!("{} → {}: {explanation}", boundary.left_segment, boundary.right_segment),
                            );
                        }
                    },
                );
            });
    }
}

fn seconds(value: f64) -> String {
    format!("{} s", fmt_num(value))
}

fn timeline_ranges(segments: &[SegmentSpan], observed: Option<[f64; 2]>) -> Vec<(Option<usize>, [f64; 2])> {
    if segments.is_empty() {
        return observed.into_iter().map(|range| (None, range)).collect();
    }
    segments
        .iter()
        .filter_map(|segment| segment.observed_range_s.map(|range| (Some(segment.number), range)))
        .collect()
}

fn show_timeline(ui: &mut egui::Ui, id: egui::Id, channel: &ChannelReview) {
    const PLOT_SEGMENTS: usize = 128;
    let color = ui.visuals().selection.stroke.color;
    let trigger_color = ui.visuals().warn_fg_color;
    let segments = &channel.segments[..channel.segments.len().min(PLOT_SEGMENTS)];
    let ranges = timeline_ranges(segments, channel.observed_range_s);
    Plot::new(id.with("relative-timeline"))
        .height(125.0)
        .show_axes([true, false])
        .show_grid([true, false])
        .x_axis_label(tr!("Kanalrelative Zeit (s)", "Channel-relative time (s)"))
        .show(ui, |plot| {
            for (number, [start, end]) in ranges {
                let name = number.map_or_else(
                    || tr!("Beobachteter Zeitbereich", "Observed time range").into(),
                    |number| tr_fmt!("Segment {number}", "Segment {number}"),
                );
                if start == end {
                    plot.points(Points::new(name, vec![[start, 0.0]]).radius(3.0).color(color));
                } else {
                    plot.line(Line::new(name, vec![[start, 0.0], [end, 0.0]]).width(4.0).color(color));
                }
            }
            if channel.trigger.is_recorded() {
                plot.vline(VLine::new(tr!("Kanaltrigger", "Channel trigger"), 0.0).color(trigger_color));
            }
        });
    if channel.segments.len() > PLOT_SEGMENTS {
        ui.weak(tr_fmt!(
            "Kurve: erste {PLOT_SEGMENTS} Segmente. Vollständige Liste unten.",
            "Timeline: first {PLOT_SEGMENTS} segments. See complete list below."
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acquisition_panic_becomes_a_completed_error() {
        let error = inspect_caught(|| panic!("fixture failure")).unwrap_err();
        assert!(error.contains("fixture failure"));
    }

    #[test]
    fn timeline_keeps_the_original_number_after_skipping_an_unplottable_segment() {
        let segments = [
            SegmentSpan {
                number: 2,
                first_sample: 0,
                samples: 1,
                observed_range_s: None,
            },
            SegmentSpan {
                number: 7,
                first_sample: 1,
                samples: 2,
                observed_range_s: Some([10.0, 11.0]),
            },
        ];
        assert_eq!(timeline_ranges(&segments, None), vec![(Some(7), [10.0, 11.0])]);
    }
}
