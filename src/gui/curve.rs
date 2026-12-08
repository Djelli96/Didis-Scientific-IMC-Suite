//! FAMOS-inspired measurement curves with original-sample A/B cursors.
use crate::analysis::pulse::{MeasuredPeak, PeakMode, measured_peak, time_label};
use crate::data::{Channel, Dataset};
use crate::dsp::decimate_minmax;
use crate::report::fmt_num;
use eframe::egui::{self, Color32, RichText};
use egui_plot::{HLine, Legend, Line, Plot, PlotPoint, PlotPoints, Points, Text, VLine};
use std::{
    collections::HashMap,
    sync::{Arc, Weak},
};

pub const COLORS: [Color32; 8] = [
    Color32::from_rgb(0, 83, 166),
    Color32::from_rgb(211, 37, 48),
    Color32::from_rgb(0, 128, 88),
    Color32::from_rgb(145, 64, 160),
    Color32::from_rgb(210, 119, 0),
    Color32::from_rgb(0, 139, 160),
    Color32::from_rgb(65, 65, 65),
    Color32::from_rgb(180, 75, 120),
];
#[derive(Clone, Debug)]
pub struct CurveSettings {
    pub overlay: bool,
    pub grid: bool,
    pub cursors: bool,
    pub next_b: bool,
    pub a: Option<f64>,
    pub b: Option<f64>,
    pub reset: u64,
}
impl Default for CurveSettings {
    fn default() -> Self {
        Self {
            overlay: false,
            grid: true,
            cursors: false,
            next_b: false,
            a: None,
            b: None,
            reset: 0,
        }
    }
}

#[derive(Default)]
pub(super) struct CurveCache {
    dataset: Weak<Dataset>,
    points: HashMap<usize, Arc<[PlotPoint]>>,
    statistics: HashMap<usize, ChannelStatistics>,
}

pub(super) type PlotChannel<'a> = (&'a Channel, Arc<[PlotPoint]>);

#[derive(Clone, Copy)]
pub(super) struct ChannelStatistics {
    pub min: f64,
    pub max: f64,
    pub sample_rate: Option<f64>,
}

impl CurveCache {
    pub fn select_dataset(&mut self, dataset: &Arc<Dataset>) {
        // A Weak handle does not keep the measurement values alive, but still
        // distinguishes every copy-on-write dataset revision.
        if self.dataset.as_ptr() != Arc::as_ptr(dataset) {
            self.dataset = Arc::downgrade(dataset);
            self.points.clear();
            self.statistics.clear();
        }
    }

    pub fn points(&mut self, index: usize, channel: &Channel) -> Arc<[PlotPoint]> {
        self.points
            .entry(index)
            .or_insert_with(|| {
                let (x, y) = decimate_minmax(&channel.x_values(), &channel.values, 12_000);
                x.into_iter().zip(y).map(|(x, y)| PlotPoint::new(x, y)).collect()
            })
            .clone()
    }

    pub fn statistics(&mut self, index: usize, channel: &Channel) -> ChannelStatistics {
        *self.statistics.entry(index).or_insert_with(|| {
            let (min, max) = channel
                .values
                .iter()
                .copied()
                .filter(|v| v.is_finite())
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(min, max), value| (min.min(value), max.max(value)));
            ChannelStatistics {
                min,
                max,
                sample_rate: channel.sample_rate(),
            }
        })
    }
}

/// Returns a real acquired point, never an interpolation or a thinned plot point.
pub fn nearest_sample(ch: &Channel, t: f64) -> Option<MeasuredPeak> {
    ch.values
        .iter()
        .enumerate()
        .filter_map(|(i, &v)| {
            let x = ch.x_at(i);
            (x.is_finite() && v.is_finite()).then_some(MeasuredPeak { index: i, time: x, value: v })
        })
        .min_by(|a, b| (a.time - t).abs().total_cmp(&(b.time - t).abs()))
}

pub fn toolbar(ui: &mut egui::Ui, view: &mut CurveSettings, peak: &mut bool, in_view: &mut bool) {
    ui.horizontal_wrapped(|ui| {
        if ui.button(tr!("Alles anzeigen", "Fit all")).clicked() {
            view.reset = view.reset.wrapping_add(1);
        }
        ui.checkbox(&mut view.overlay, tr!("Gleiche Einheiten überlagern", "Overlay matching units"));
        ui.checkbox(&mut view.grid, tr!("Raster", "Grid"));
        ui.checkbox(peak, "Peak");
        if *peak {
            ui.checkbox(in_view, tr!("im Ausschnitt", "in view"));
        }
        ui.separator();
        ui.checkbox(&mut view.cursors, tr!("Messcursor A/B", "Measurement cursors A/B"));
        if view.cursors {
            ui.selectable_value(&mut view.next_b, false, tr!("A setzen", "Set A"));
            ui.selectable_value(&mut view.next_b, true, tr!("B setzen", "Set B"));
            if ui.small_button(tr!("Löschen", "Clear")).clicked() {
                view.a = None;
                view.b = None;
                view.next_b = false;
            }
        }
    });
    ui.weak(if view.cursors {
        tr!(
            "In die Kurve klicken: Cursor rastet am Originalsample ein. Rechts ziehen: Ausschnitt vergrößern.",
            "Click a curve to snap a cursor to an original sample. Drag the right mouse button to zoom a region."
        )
    } else {
        tr!(
            "Mausrad: Zoom · Ziehen: Verschieben · Rechts ziehen: Bereichszoom · Doppelklick: Gesamtansicht",
            "Scroll: zoom · Drag: pan · Right-drag: region zoom · Double-click: fit all"
        )
    });
}

#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &mut egui::Ui,
    channels: &[PlotChannel<'_>],
    id: &str,
    view: &mut CurveSettings,
    show_peak: bool,
    peak_in_view: bool,
    mode: PeakMode,
    height: f32,
) {
    if channels.is_empty() {
        return;
    }
    let first_channel = channels[0].0;
    let x_unit = first_channel.x_unit.as_str();
    let x_label = if first_channel.x_is_time {
        tr!("Zeit [s]", "Time [s]").to_string()
    } else {
        format!("X [{x_unit}]")
    };
    let mut peak_labels = Vec::new();
    let reset_key = egui::Id::unique((id, "reset"));
    let seen = ui.ctx().data_mut(|d| d.get_temp::<u64>(reset_key));
    let mut plot = Plot::new(id)
        .height(height)
        .show_grid([view.grid, view.grid])
        .show_axes([true, true])
        .x_axis_label(x_label)
        .y_axis_label(first_channel.unit.clone())
        .y_axis_min_width(64.0)
        .legend(Legend::default())
        .set_margin_fraction(egui::vec2(0.025, 0.12))
        .allow_drag(!view.cursors)
        .x_axis_formatter(|v, _| fmt_num(v.value))
        .y_axis_formatter(|v, _| fmt_num(v.value));
    if seen != Some(view.reset) {
        plot = plot.reset();
        ui.ctx().data_mut(|d| d.insert_temp(reset_key, view.reset));
    }
    if channels.iter().all(|(channel, _)| channel.x_is_time) {
        plot = plot.link_axis(egui::Id::unique("measurement-linked-time"), [true, false]);
    }
    let response = egui::Frame::new()
        .fill(Color32::WHITE)
        .stroke(egui::Stroke::new(1.0, Color32::from_gray(188)))
        .inner_margin(6.0)
        .show(ui, |ui| {
            // Curves remain high-contrast even when the surrounding app uses a dark theme.
            ui.style_mut().visuals = egui::Visuals::light();
            ui.style_mut().visuals.extreme_bg_color = Color32::from_rgb(250, 251, 252);
            plot.show(ui, |pu| {
                for (k, (ch, points)) in channels.iter().enumerate() {
                    let color = COLORS[k % COLORS.len()];
                    pu.line(Line::new(ch.label(), PlotPoints::Borrowed(points)).width(1.2).color(color));
                    if show_peak {
                        let range = peak_in_view.then(|| {
                            let b = pu.plot_bounds();
                            (b.min()[0], b.max()[0])
                        });
                        if let Some(p) = measured_peak(ch, range, mode) {
                            let label = format!("Peak {} {} · {} {x_unit}", fmt_num(p.value), ch.unit, time_label(p.time));
                            peak_labels.push(format!("{}: {label}", ch.name));
                            pu.points(Points::new(label.clone(), vec![[p.time, p.value]]).radius(4.5).color(color));
                            pu.text(
                                Text::new(
                                    "",
                                    PlotPoint::new(p.time, p.value),
                                    RichText::new(label).color(color).background_color(Color32::from_rgb(255, 255, 225)),
                                )
                                .anchor(if p.value >= 0.0 { egui::Align2::LEFT_TOP } else { egui::Align2::LEFT_BOTTOM })
                                .allow_hover(false),
                            );
                        }
                    }
                }
                if view.cursors {
                    for (target, name, color) in [(view.a, "A", Color32::from_rgb(120, 50, 140)), (view.b, "B", Color32::from_rgb(160, 85, 0))] {
                        if let Some(t) = target
                            && let Some(p) = nearest_sample(first_channel, t)
                        {
                            pu.vline(VLine::new(name, p.time).color(color));
                            pu.hline(HLine::new(name, p.value).color(color));
                            pu.points(Points::new(name, vec![[p.time, p.value]]).radius(4.0).color(color));
                        }
                    }
                    if pu.response().clicked()
                        && let Some(pos) = pu.pointer_coordinate()
                        && let Some(p) = nearest_sample(first_channel, pos.x)
                    {
                        if view.next_b {
                            view.b = Some(p.time);
                        } else {
                            view.a = Some(p.time);
                        }
                        view.next_b = !view.next_b;
                    }
                }
            })
        })
        .inner;
    if response.response.double_clicked() {
        ui.ctx().request_repaint();
    }
    if show_peak {
        for label in peak_labels {
            ui.label(RichText::new(label).monospace().size(12.0));
        }
    }
    if view.cursors {
        for (ch, _) in channels {
            let a = view.a.and_then(|t| nearest_sample(ch, t));
            let b = view.b.and_then(|t| nearest_sample(ch, t));
            ui.horizontal_wrapped(|ui| {
                ui.strong(&ch.name);
                if let Some(p) = a {
                    ui.monospace(format!("A: x={} {x_unit} · y={} {}", time_label(p.time), fmt_num(p.value), ch.unit));
                }
                if let Some(p) = b {
                    ui.monospace(format!("B: x={} {x_unit} · y={} {}", time_label(p.time), fmt_num(p.value), ch.unit));
                }
                if let Some((a, b)) = a.zip(b) {
                    ui.monospace(format!(
                        "Δx={} {x_unit} · Δy={} {}",
                        time_label(b.time - a.time),
                        fmt_num(b.value - a.value),
                        ch.unit
                    ));
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cursor_snaps_to_original_sample_not_interpolated_position() {
        let ch = Channel {
            name: "I".into(),
            unit: "A".into(),
            comment: String::new(),
            values: vec![0.0, 42.0, 0.0],
            x: crate::data::XAxis::Explicit(vec![0.0, 0.000002, 0.000003]),
            x_is_time: true,
            x_unit: "s".into(),
            source_x_unit: "s".into(),
            metadata: Default::default(),
        };
        let p = nearest_sample(&ch, 0.0000019).unwrap();
        assert_eq!(p.index, 1);
        assert_eq!(p.value, 42.0);
        assert_eq!(p.time, 0.000002);
    }

    #[test]
    fn curve_cache_reuses_points_and_refreshes_for_new_dataset_revision() {
        let channel = Channel {
            name: "I".into(),
            unit: "A".into(),
            comment: String::new(),
            values: vec![1.0, 3.0],
            x: crate::data::XAxis::Uniform { dx: 1.0, x0: 0.0 },
            x_is_time: true,
            x_unit: "s".into(),
            source_x_unit: "s".into(),
            metadata: Default::default(),
        };
        let mut data = Arc::new(Dataset {
            channels: vec![channel],
            ..Default::default()
        });
        let mut cache = CurveCache::default();
        cache.select_dataset(&data);
        let first = cache.points(0, &data.channels[0]);
        cache.select_dataset(&data);
        assert!(Arc::ptr_eq(&first, &cache.points(0, &data.channels[0])));
        assert_eq!(cache.statistics(0, &data.channels[0]).max, 3.0);
        Arc::make_mut(&mut data).channels[0].values[1] = 5.0;
        cache.select_dataset(&data);
        assert!(!Arc::ptr_eq(&first, &cache.points(0, &data.channels[0])));
        assert_eq!(cache.statistics(0, &data.channels[0]).max, 5.0);
    }
}
