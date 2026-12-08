//! Interaktive Anzeige von [`PlotSpec`]s mit egui_plot (Zoom, Verschieben, Legende).
//! Heatmaps (Spektrogramm, Wavelet, Korrelationsmatrix) werden als Textur gezeichnet.

use std::collections::HashMap;

use eframe::egui::{self, Color32, ColorImage, TextureHandle, TextureOptions};
use egui_plot::{Bar, BarChart, BoxElem, BoxPlot, BoxSpread, GridMark, HLine, Legend, Line, Plot, PlotImage, PlotPoint, PlotPoints, Points, Text, VLine};

use crate::report::model::{PlotSpec, SeriesStyle, fmt_num};
use crate::report::plots::{DIVERGING, VIRIDIS, lerp_color};

/// Texturen für Heatmaps, je Diagramm-ID.
#[derive(Default)]
pub struct Textures {
    map: HashMap<String, TextureHandle>,
}

impl Textures {
    pub fn clear(&mut self) {
        self.map.clear();
    }
}

fn tf(v: f64, log: bool) -> f64 {
    if log { if v > 0.0 { v.log10() } else { f64::NAN } } else { v }
}

fn axis_fmt(log: bool) -> impl Fn(GridMark, &std::ops::RangeInclusive<f64>) -> String {
    move |m: GridMark, _r: &std::ops::RangeInclusive<f64>| if log { fmt_num(10f64.powf(m.value)) } else { fmt_num(m.value) }
}

/// Reihenfarben (Tableau 10) – jede Kurve und jede Markierungsgruppe eigene Farbe.
const PALETTE: [Color32; 10] = [
    Color32::from_rgb(0, 83, 166),
    Color32::from_rgb(211, 37, 48),
    Color32::from_rgb(0, 128, 88),
    Color32::from_rgb(214, 39, 40),
    Color32::from_rgb(148, 103, 189),
    Color32::from_rgb(140, 86, 75),
    Color32::from_rgb(227, 119, 194),
    Color32::from_rgb(127, 127, 127),
    Color32::from_rgb(188, 189, 34),
    Color32::from_rgb(23, 190, 207),
];

/// Farbe je Beschriftung: gleiche Beschriftung (z. B. alle BPFO-Harmonischen) = gleiche Farbe.
fn label_color(labels: &mut Vec<String>, label: &str, offset: usize) -> Color32 {
    let k = labels.iter().position(|l| l == label).unwrap_or_else(|| {
        labels.push(label.to_string());
        labels.len() - 1
    });
    PALETTE[(offset + k) % PALETTE.len()]
}

fn color(c: plotters::style::RGBColor) -> Color32 {
    Color32::from_rgb(c.0, c.1, c.2)
}

/// Pool finite samples into texture pixels, top row (highest Y) first.
/// The caller still draws the texture across the original axis extents.
fn max_pool_heatmap<'a>(width: usize, rows: &'a [usize], z: &'a [Vec<f64>], max_side: usize) -> ([usize; 2], impl Iterator<Item = f64> + 'a) {
    let w = width.min(max_side);
    let h = rows.len().min(max_side);
    let partition = |index: usize, source: usize, bins: usize| index * (source / bins) + index * (source % bins) / bins;
    let pixels = (0..h).rev().flat_map(move |row| {
        let visible = &rows[partition(row, rows.len(), h)..partition(row + 1, rows.len(), h)];
        (0..w).map(move |col| {
            let start = partition(col, width, w);
            let end = partition(col + 1, width, w);
            visible
                .iter()
                .filter_map(|&i| z.get(i))
                .filter_map(|samples| samples.get(start..end.min(samples.len())))
                .flatten()
                .copied()
                .filter(|value| value.is_finite())
                .fold(f64::NAN, f64::max)
        })
    });
    ([w, h], pixels)
}

/// Zeigt ein Diagramm. `id` muss innerhalb der Ansicht eindeutig sein.
pub fn show(ui: &mut egui::Ui, spec: &PlotSpec, id: &str, textures: &mut Textures, height: f32) {
    egui::Frame::new()
        .fill(Color32::WHITE)
        .stroke(egui::Stroke::new(1.0, Color32::from_gray(188)))
        .inner_margin(8.0)
        .show(ui, |ui| {
            ui.style_mut().visuals = egui::Visuals::light();
            ui.style_mut().visuals.extreme_bg_color = Color32::from_rgb(250, 251, 252);
            show_inner(ui, spec, id, textures, height);
        });
}

fn show_inner(ui: &mut egui::Ui, spec: &PlotSpec, id: &str, textures: &mut Textures, height: f32) {
    ui.label(egui::RichText::new(spec.title()).strong());
    match spec {
        PlotSpec::Xy {
            x_label,
            y_label,
            series,
            log_x,
            log_y,
            vlines,
            hlines,
            ..
        } => {
            let (lx, ly) = (*log_x, *log_y);
            let mut plot = Plot::new(id.to_string())
                .height(height)
                .set_margin_fraction(egui::vec2(0.025, 0.12))
                .y_axis_min_width(64.0)
                .x_axis_label(x_label.clone())
                .y_axis_label(y_label.clone())
                .x_axis_formatter(axis_fmt(lx))
                .y_axis_formatter(axis_fmt(ly));
            if series.len() > 1 || !vlines.is_empty() {
                plot = plot.legend(Legend::default());
            }
            plot.show(ui, |pu| {
                for (k, s) in series.iter().enumerate() {
                    let col = PALETTE[k % PALETTE.len()];
                    let pts: Vec<[f64; 2]> =
                        s.x.iter()
                            .zip(&s.y)
                            .map(|(x, y)| [tf(*x, lx), tf(*y, ly)])
                            .filter(|p| p[0].is_finite() && p[1].is_finite())
                            .collect();
                    match s.style {
                        SeriesStyle::Line => pu.line(Line::new(s.name.clone(), PlotPoints::from(pts)).color(col).width(1.5)),
                        SeriesStyle::Points => {
                            if pts.len() == 1 {
                                pu.text(
                                    Text::new("", PlotPoint::new(pts[0][0], pts[0][1]), egui::RichText::new(&s.name).color(col)).anchor(egui::Align2::LEFT_TOP),
                                );
                            }
                            pu.points(Points::new(s.name.clone(), PlotPoints::from(pts)).color(col).radius(4.0));
                        }
                        SeriesStyle::Bars | SeriesStyle::Stems => {
                            let mut xs: Vec<f64> = pts.iter().map(|p| p[0]).collect();
                            xs.sort_by(|a, b| a.total_cmp(b));
                            let step = xs.windows(2).map(|w| w[1] - w[0]).filter(|d| *d > 0.0).fold(f64::INFINITY, f64::min);
                            let step = if step.is_finite() { step } else { 1.0 };
                            let w = if s.style == SeriesStyle::Bars { 0.8 * step } else { 0.15 * step };
                            let bars: Vec<Bar> = pts.iter().map(|p| Bar::new(p[0], p[1]).width(w)).collect();
                            pu.bar_chart(BarChart::new(s.name.clone(), bars).color(col));
                        }
                    }
                }
                let mut seen: Vec<String> = Vec::new();
                for (v, label) in vlines {
                    let v = tf(*v, lx);
                    if v.is_finite() {
                        let c = label_color(&mut seen, label, series.len());
                        pu.vline(VLine::new(label.clone(), v).color(c).width(1.0));
                    }
                }
                for (v, label) in hlines {
                    let v = tf(*v, ly);
                    if v.is_finite() {
                        let c = label_color(&mut seen, label, series.len());
                        pu.hline(HLine::new(label.clone(), v).color(c).width(1.5));
                    }
                }
            });
        }
        PlotSpec::Heatmap {
            x_label,
            y_label,
            z_label,
            x,
            y,
            z,
            log_y,
            ..
        } => {
            let ly = *log_y;
            let rows: Vec<usize> = (0..y.len()).filter(|&i| tf(y[i], ly).is_finite()).collect();
            let max_side = ui.ctx().input(|i| i.max_texture_side);
            if x.is_empty() || rows.is_empty() || max_side == 0 {
                ui.label(tr!("Keine darstellbaren Daten", "No plottable data"));
                return;
            }
            let (zmin, zmax) = z
                .iter()
                .flatten()
                .filter(|v| v.is_finite())
                .fold((f64::INFINITY, f64::NEG_INFINITY), |a, v| (a.0.min(*v), a.1.max(*v)));
            let span = if zmax > zmin { zmax - zmin } else { 1.0 };
            let key = format!("{id}-heat-{max_side}");
            let tex = textures
                .map
                .entry(key)
                .or_insert_with(|| {
                    let (size, values) = max_pool_heatmap(x.len(), &rows, z, max_side);
                    let pixels = values
                        .map(|v| {
                            if v.is_finite() {
                                color(lerp_color(&VIRIDIS, (v - zmin) / span))
                            } else {
                                Color32::GRAY
                            }
                        })
                        .collect();
                    let img = ColorImage::new(size, pixels);
                    ui.ctx().load_texture(format!("{id}-tex"), img, TextureOptions::NEAREST)
                })
                .clone();
            let (x0, x1) = (x[0], x[x.len() - 1]);
            let (y0, y1) = (tf(y[rows[0]], ly), tf(y[rows[rows.len() - 1]], ly));
            let dx = if x.len() > 1 { (x1 - x0) / (x.len() - 1) as f64 } else { 1.0 };
            let dy = if rows.len() > 1 { (y1 - y0) / (rows.len() - 1) as f64 } else { 1.0 };
            let size = egui::vec2((x1 - x0 + dx) as f32, (y1 - y0 + dy) as f32);
            let center = PlotPoint::new((x0 + x1) / 2.0, (y0 + y1) / 2.0);
            ui.horizontal(|ui| {
                ui.label(format!("{z_label}:"));
                ui.label(fmt_num(zmin));
                colorbar(ui, &VIRIDIS);
                ui.label(fmt_num(zmax));
            });
            Plot::new(id.to_string())
                .height(height)
                .x_axis_label(x_label.clone())
                .y_axis_label(y_label.clone())
                .y_axis_formatter(axis_fmt(ly))
                .show(ui, |pu| pu.image(PlotImage::new(tr!("Farbkarte", "Heatmap"), tex.id(), center, size)));
        }
        PlotSpec::Boxes { y_label, items, .. } => {
            let names: Vec<String> = items.iter().map(|i| i.0.clone()).collect();
            Plot::new(id.to_string())
                .height(height)
                .y_axis_label(y_label.clone())
                .x_axis_formatter(move |m, _| {
                    if (m.value - m.value.round()).abs() < 1e-9 {
                        names.get(m.value.round() as usize).cloned().unwrap_or_default()
                    } else {
                        String::new()
                    }
                })
                .show(ui, |pu| {
                    for (k, (name, b)) in items.iter().enumerate() {
                        let e = BoxElem::new(k as f64, BoxSpread::new(b.whisker_lo, b.q1, b.median, b.q3, b.whisker_hi))
                            .name(name.clone())
                            .box_width(0.5);
                        pu.box_plot(BoxPlot::new(name.clone(), vec![e]));
                    }
                });
        }
        PlotSpec::Matrix { labels, values, .. } => {
            let n = labels.len();
            if n == 0 {
                return;
            }
            let key = format!("{id}-matrix");
            let tex = textures
                .map
                .entry(key)
                .or_insert_with(|| {
                    let mut img = ColorImage::new([n, n], vec![Color32::GRAY; n * n]);
                    for i in 0..n {
                        for j in 0..n {
                            let v = values.get(i).and_then(|r| r.get(j)).copied().unwrap_or(f64::NAN);
                            img.pixels_mut()[i * n + j] = if v.is_finite() {
                                color(lerp_color(&DIVERGING, (v + 1.0) / 2.0))
                            } else {
                                Color32::GRAY
                            };
                        }
                    }
                    ui.ctx().load_texture(format!("{id}-mtex"), img, TextureOptions::NEAREST)
                })
                .clone();
            let lx = labels.clone();
            let ly = labels.clone();
            ui.horizontal(|ui| {
                ui.label("−1");
                colorbar(ui, &DIVERGING);
                ui.label("+1");
            });
            Plot::new(id.to_string())
                .height(height.max(60.0 + 40.0 * n as f32).min(600.0))
                .data_aspect(1.0)
                .x_axis_formatter(move |m, _| {
                    if (m.value - m.value.round()).abs() < 1e-9 {
                        lx.get(m.value.round() as usize).cloned().unwrap_or_default()
                    } else {
                        String::new()
                    }
                })
                .y_axis_formatter(move |m, _| {
                    let i = (n as f64 - 1.0 - m.value).round();
                    if (m.value - m.value.round()).abs() < 1e-9 && i >= 0.0 {
                        ly.get(i as usize).cloned().unwrap_or_default()
                    } else {
                        String::new()
                    }
                })
                .show(ui, |pu| {
                    pu.image(PlotImage::new(
                        "Matrix",
                        tex.id(),
                        PlotPoint::new((n as f64 - 1.0) / 2.0, (n as f64 - 1.0) / 2.0),
                        egui::vec2(n as f32, n as f32),
                    ));
                    if n <= 12 {
                        for i in 0..n {
                            for j in 0..n {
                                if let Some(v) = values.get(i).and_then(|r| r.get(j)).filter(|v| v.is_finite()) {
                                    let tc = if v.abs() > 0.6 { Color32::WHITE } else { Color32::BLACK };
                                    pu.text(Text::new(
                                        "",
                                        PlotPoint::new(j as f64, (n - 1 - i) as f64),
                                        egui::RichText::new(format!("{v:.2}").replace('.', tr!(",", "."))).color(tc),
                                    ));
                                }
                            }
                        }
                    }
                });
        }
    }
}

fn colorbar(ui: &mut egui::Ui, stops: &[(u8, u8, u8)]) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(160.0, 12.0), egui::Sense::hover());
    let p = ui.painter();
    let n = 40;
    for k in 0..n {
        let t0 = k as f32 / n as f32;
        let r = egui::Rect::from_min_max(
            egui::pos2(rect.left() + t0 * rect.width(), rect.top()),
            egui::pos2(rect.left() + (k + 1) as f32 / n as f32 * rect.width(), rect.bottom()),
        );
        p.rect_filled(r, 0.0, color(lerp_color(stops, (k as f64 + 0.5) / n as f64)));
    }
}

#[cfg(test)]
mod tests {
    use super::max_pool_heatmap;

    #[test]
    fn heatmap_max_pool_respects_texture_limit_and_preserves_peak() {
        let mut z = vec![vec![0.0; 70_000]; 10];
        z[9][69_999] = 123.0;
        z[0][0] = 17.0;
        let rows: Vec<_> = (0..10).collect();
        let (size, values) = max_pool_heatmap(70_000, &rows, &z, 8192);
        assert_eq!(size, [8192, 10]);
        let values: Vec<_> = values.collect();
        assert_eq!(values.len(), size[0] * size[1]);
        assert_eq!(values[size[0] - 1], 123.0);
        assert_eq!(values[size[0] * 9], 17.0);
        assert_eq!(values.into_iter().fold(f64::NEG_INFINITY, f64::max), 123.0);
    }

    #[test]
    fn heatmap_max_pool_reduces_both_axes_and_keeps_missing_cells() {
        let z = vec![vec![1.0, 3.0], vec![], vec![0.0, 0.0, -2.0, -1.0], vec![0.0, 0.0, -4.0, -3.0]];
        let (size, values) = max_pool_heatmap(4, &[0, 1, 2, 3], &z, 2);
        let values: Vec<_> = values.collect();
        assert_eq!(size, [2, 2]);
        assert_eq!(&values[..3], &[0.0, -1.0, 3.0]);
        assert!(values[3].is_nan());
    }
}
