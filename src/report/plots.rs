//! Rendert [`PlotSpec`]s mit plotters als PNG im Speicher – ohne temporäre Dateien.
//! Dieselben Bilder landen im PDF-, Word-, PowerPoint- und Excel-Bericht.

use std::io::Cursor;

use anyhow::{Result, anyhow};
use plotters::coord::Shift;
use plotters::prelude::*;
use plotters::style::text_anchor::{HPos, Pos, VPos};

use super::model::{BoxStats, PlotSpec, Series, SeriesStyle, fmt_num};

pub const WIDTH: u32 = 1200;
pub const HEIGHT: u32 = 680;

const FONT: &str = "sans-serif";

const PALETTE: [RGBColor; 8] = [
    RGBColor(0, 83, 166),
    RGBColor(211, 37, 48),
    RGBColor(0, 128, 88),
    RGBColor(214, 39, 40),
    RGBColor(148, 103, 189),
    RGBColor(140, 86, 75),
    RGBColor(227, 119, 194),
    RGBColor(127, 127, 127),
];

type Area<'a> = DrawingArea<BitMapBackend<'a>, Shift>;

/// Lineare Achse mit vorgegebenen Teilstrichen (für log-Achsen auf log10-Werten,
/// kategoriale Achsen und „schöne“ 1-2-5-Raster).
#[derive(Clone)]
struct Axis {
    lo: f64,
    hi: f64,
    ticks: Vec<f64>,
}

fn axis(r: std::ops::Range<f64>, ticks: Vec<f64>) -> Axis {
    Axis { lo: r.start, hi: r.end, ticks }
}

impl Ranged for Axis {
    type FormatOption = plotters::coord::ranged1d::NoDefaultFormatting;
    type ValueType = f64;

    fn map(&self, v: &f64, limit: (i32, i32)) -> i32 {
        let span = self.hi - self.lo;
        let f = if span != 0.0 { (v - self.lo) / span } else { 0.5 };
        limit.0 + (f * (limit.1 - limit.0) as f64).round() as i32
    }

    fn key_points<H: plotters::coord::ranged1d::KeyPointHint>(&self, hint: H) -> Vec<f64> {
        if hint.weight().allow_light_points() {
            return vec![];
        }
        self.ticks
            .iter()
            .copied()
            .filter(|t| *t >= self.lo.min(self.hi) && *t <= self.lo.max(self.hi))
            .collect()
    }

    fn range(&self) -> std::ops::Range<f64> {
        self.lo..self.hi
    }
}

impl plotters::coord::ranged1d::ValueFormatter<f64> for Axis {
    fn format(v: &f64) -> String {
        fmt_num(*v)
    }
}

fn e<E: std::fmt::Debug>(err: E) -> anyhow::Error {
    anyhow!(tr_fmt!("Diagramm konnte nicht gezeichnet werden: {err:?}", "Could not draw the plot: {err:?}"))
}

/// Rendert ein Diagramm als PNG-Datei im Speicher.
pub fn render_png(spec: &PlotSpec, w: u32, h: u32) -> Result<Vec<u8>> {
    let rgb = render_rgb(spec, w, h)?;
    let img = image::RgbImage::from_raw(w, h, rgb).ok_or_else(|| anyhow!(tr!("Bildpuffer ungültig", "Invalid image buffer")))?;
    let mut png = Vec::new();
    img.write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)?;
    Ok(png)
}

/// Rendert ein Diagramm als RGB-Rohdaten (für den PDF-Export ohne PNG-Umweg).
pub fn render_rgb(spec: &PlotSpec, w: u32, h: u32) -> Result<Vec<u8>> {
    let mut buf = vec![255u8; (w * h * 3) as usize];
    {
        let root = BitMapBackend::with_buffer(&mut buf, (w, h)).into_drawing_area();
        root.fill(&WHITE).map_err(e)?;
        match spec {
            PlotSpec::Xy {
                title,
                x_label,
                y_label,
                series,
                log_x,
                log_y,
                vlines,
                hlines,
            } => draw_xy(&root, title, x_label, y_label, series, *log_x, *log_y, vlines, hlines)?,
            PlotSpec::Heatmap {
                title,
                x_label,
                y_label,
                z_label,
                x,
                y,
                z,
                log_y,
            } => draw_heatmap(&root, title, x_label, y_label, z_label, x, y, z, *log_y)?,
            PlotSpec::Boxes { title, y_label, items } => draw_boxes(&root, title, y_label, items)?,
            PlotSpec::Matrix { title, labels, values } => draw_matrix(&root, title, labels, values)?,
        }
        root.present().map_err(e)?;
    }
    Ok(buf)
}

/// „Schöne“ Teilstriche (1-2-5-Raster) im Bereich [lo, hi].
pub fn nice_ticks(lo: f64, hi: f64, target: usize) -> Vec<f64> {
    if hi.partial_cmp(&lo) != Some(std::cmp::Ordering::Greater) || !lo.is_finite() || !hi.is_finite() {
        return vec![lo];
    }
    let raw = (hi - lo) / target.max(2) as f64;
    let mag = 10f64.powf(raw.log10().floor());
    let step = [1.0, 2.0, 2.5, 5.0, 10.0].iter().map(|m| m * mag).find(|s| *s >= raw).unwrap_or(10.0 * mag);
    let start = (lo / step).ceil() * step;
    let mut v = Vec::new();
    let mut t = start;
    while t <= hi + step * 1e-9 && v.len() < 100 {
        v.push(if t.abs() < step * 1e-9 { 0.0 } else { t });
        t += step;
    }
    v
}

fn log_ticks(lo: f64, hi: f64) -> Vec<f64> {
    // Daten sind bereits log10-transformiert → ganze Dekaden, bei wenigen Dekaden auch 2 und 5
    let (a, b) = (lo.floor() as i32, hi.ceil() as i32);
    let mut v = Vec::new();
    for d in a..=b {
        for m in if b - a <= 3 { &[1.0, 2.0, 5.0][..] } else { &[1.0][..] } {
            let t = d as f64 + f64::log10(*m);
            if t >= lo - 1e-9 && t <= hi + 1e-9 {
                v.push(t);
            }
        }
    }
    if v.len() < 2 { nice_ticks(lo, hi, 6) } else { v }
}

fn tick_label(v: f64, log: bool) -> String {
    if log { fmt_num(10f64.powf(v)) } else { fmt_num(v) }
}

fn finite_range(vals: impl Iterator<Item = f64>) -> Option<(f64, f64)> {
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for v in vals.filter(|v| v.is_finite()) {
        lo = lo.min(v);
        hi = hi.max(v);
    }
    (lo <= hi).then_some((lo, hi))
}

fn pad(lo: f64, hi: f64, frac: f64) -> (f64, f64) {
    if hi > lo {
        let d = (hi - lo) * frac;
        (lo - d, hi + d)
    } else {
        let d = if lo == 0.0 { 1.0 } else { lo.abs() * 0.1 };
        (lo - d, hi + d)
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_xy(
    root: &Area,
    title: &str,
    x_label: &str,
    y_label: &str,
    series: &[Series],
    log_x: bool,
    log_y: bool,
    vlines: &[(f64, String)],
    hlines: &[(f64, String)],
) -> Result<()> {
    let tf = |v: f64, log: bool| if log { if v > 0.0 { v.log10() } else { f64::NAN } } else { v };
    let data: Vec<Vec<(f64, f64)>> = series
        .iter()
        .map(|s| s.x.iter().zip(&s.y).map(|(x, y)| (tf(*x, log_x), tf(*y, log_y))).collect())
        .collect();
    let Some((x0, x1)) = finite_range(data.iter().flatten().filter(|p| p.1.is_finite()).map(|p| p.0)) else {
        return empty(root, title);
    };
    let has_bars = series.iter().any(|s| matches!(s.style, SeriesStyle::Bars | SeriesStyle::Stems));
    let hl: Vec<f64> = hlines.iter().map(|h| tf(h.0, log_y)).filter(|v| v.is_finite()).collect();
    let Some((mut y0, mut y1)) = finite_range(data.iter().flatten().filter(|p| p.0.is_finite()).map(|p| p.1).chain(hl.iter().copied())) else {
        return empty(root, title);
    };
    if has_bars && !log_y {
        y0 = y0.min(0.0);
        y1 = y1.max(0.0);
    }
    let (x0, x1) = if has_bars {
        pad(x0, x1, 0.03)
    } else if x1 > x0 {
        (x0, x1)
    } else {
        pad(x0, x1, 0.05)
    };
    let (y0, y1) = pad(y0, y1, 0.05);
    let xk = if log_x { log_ticks(x0, x1) } else { nice_ticks(x0, x1, 10) };
    let yk = if log_y { log_ticks(y0, y1) } else { nice_ticks(y0, y1, 8) };

    let mut chart = ChartBuilder::on(root)
        .caption(title, (FONT, 27))
        .margin(18)
        .x_label_area_size(62)
        .y_label_area_size(110)
        .build_cartesian_2d(axis(x0..x1, xk), axis(y0..y1, yk))
        .map_err(e)?;
    let xf = move |v: &f64| tick_label(*v, log_x);
    let yf = move |v: &f64| tick_label(*v, log_y);
    chart
        .configure_mesh()
        .x_desc(x_label)
        .y_desc(y_label)
        .x_label_formatter(&xf)
        .y_label_formatter(&yf)
        .label_style((FONT, 18))
        .axis_desc_style((FONT, 20))
        .bold_line_style(RGBColor(215, 220, 226))
        .light_line_style(RGBColor(238, 241, 245))
        .draw()
        .map_err(e)?;

    let base = if log_y { y0 } else { 0.0f64.clamp(y0, y1) };
    // Markierungen (z. B. Lagerfrequenzen) erscheinen in der Legende statt als Text im Diagramm
    let legend = series.len() > 1 || vlines.iter().any(|v| !v.1.is_empty());
    for (k, (s, pts)) in series.iter().zip(&data).enumerate() {
        let color = PALETTE[k % PALETTE.len()];
        let name = s.name.clone();
        let pts: Vec<(f64, f64)> = pts.clone();
        match s.style {
            SeriesStyle::Line => {
                // an NaN-Lücken auftrennen
                let mut segs: Vec<Vec<(f64, f64)>> = vec![vec![]];
                for p in pts {
                    if p.0.is_finite() && p.1.is_finite() {
                        segs.last_mut().unwrap().push(p);
                    } else if !segs.last().unwrap().is_empty() {
                        segs.push(vec![]);
                    }
                }
                let mut first = true;
                for seg in segs.into_iter().filter(|s| !s.is_empty()) {
                    let a = chart.draw_series(LineSeries::new(seg, color.stroke_width(2))).map_err(e)?;
                    if first && legend {
                        a.label(name.clone())
                            .legend(move |(x, y)| PathElement::new(vec![(x, y), (x + 22, y)], color.stroke_width(3)));
                    }
                    first = false;
                }
            }
            SeriesStyle::Points => {
                if pts.len() == 1 && pts[0].0.is_finite() && pts[0].1.is_finite() {
                    let hp = if pts[0].0 > (x0 + x1) / 2.0 { HPos::Right } else { HPos::Left };
                    let vp = if pts[0].1 > (y0 + y1) / 2.0 { VPos::Top } else { VPos::Bottom };
                    chart
                        .draw_series(std::iter::once(Text::new(
                            s.name.clone(),
                            pts[0],
                            (FONT, 15).into_font().color(&color).pos(Pos::new(hp, vp)),
                        )))
                        .map_err(e)?;
                }
                let a = chart
                    .draw_series(
                        pts.into_iter()
                            .filter(|p| p.0.is_finite() && p.1.is_finite())
                            .map(|p| Circle::new(p, 4, color.filled())),
                    )
                    .map_err(e)?;
                if legend {
                    a.label(name).legend(move |(x, y)| Circle::new((x + 10, y), 4, color.filled()));
                }
            }
            SeriesStyle::Bars => {
                let mut xs: Vec<f64> = pts.iter().map(|p| p.0).filter(|v| v.is_finite()).collect();
                xs.sort_by(|a, b| a.total_cmp(b));
                let mut d: Vec<f64> = xs.windows(2).map(|w| w[1] - w[0]).filter(|v| *v > 0.0).collect();
                d.sort_by(|a, b| a.total_cmp(b));
                let w = d.first().copied().unwrap_or((x1 - x0) / 20.0) * 0.8;
                let a = chart
                    .draw_series(
                        pts.into_iter()
                            .filter(|p| p.0.is_finite() && p.1.is_finite())
                            .map(|(x, y)| Rectangle::new([(x - w / 2.0, base), (x + w / 2.0, y)], color.mix(0.85).filled())),
                    )
                    .map_err(e)?;
                if legend {
                    a.label(name)
                        .legend(move |(x, y)| Rectangle::new([(x, y - 5), (x + 16, y + 5)], color.filled()));
                }
            }
            SeriesStyle::Stems => {
                let ok: Vec<(f64, f64)> = pts.into_iter().filter(|p| p.0.is_finite() && p.1.is_finite()).collect();
                chart
                    .draw_series(ok.iter().map(|(x, y)| PathElement::new(vec![(*x, base), (*x, *y)], color.stroke_width(2))))
                    .map_err(e)?;
                let a = chart.draw_series(ok.iter().map(|p| Circle::new(*p, 4, color.filled()))).map_err(e)?;
                if legend {
                    a.label(name).legend(move |(x, y)| Circle::new((x + 10, y), 4, color.filled()));
                }
            }
        }
    }
    let mark = RGBColor(200, 30, 30);
    // Je Beschriftung eine Farbe; gleiche Beschriftung (z. B. BPFO 1×–3×) = gleiche Farbe, ein Legendeneintrag
    let mut groups: Vec<&str> = Vec::new();
    for (_, label) in vlines {
        if !groups.contains(&label.as_str()) {
            groups.push(label.as_str());
        }
    }
    for (g, label) in groups.iter().enumerate() {
        let color = if label.is_empty() {
            mark
        } else {
            PALETTE[(series.len() + g) % PALETTE.len()]
        };
        let xs: Vec<f64> = vlines
            .iter()
            .filter(|v| v.1 == *label)
            .map(|v| tf(v.0, log_x))
            .filter(|v| v.is_finite() && *v >= x0 && *v <= x1)
            .collect();
        if xs.is_empty() {
            continue;
        }
        let a = chart
            .draw_series(xs.iter().map(|&v| PathElement::new(vec![(v, y0), (v, y1)], color.mix(0.8).stroke_width(2))))
            .map_err(e)?;
        if !label.is_empty() {
            a.label(label.to_string())
                .legend(move |(x, y)| PathElement::new(vec![(x + 10, y - 7), (x + 10, y + 7)], color.stroke_width(3)));
        }
    }
    for ((_, label), v) in hlines.iter().zip(hlines.iter().map(|h| tf(h.0, log_y))) {
        if v.is_finite() && v >= y0 && v <= y1 {
            chart
                .draw_series(std::iter::once(PathElement::new(vec![(x0, v), (x1, v)], mark.mix(0.7).stroke_width(2))))
                .map_err(e)?;
            if !label.is_empty() {
                chart
                    .draw_series(std::iter::once(Text::new(
                        label.clone(),
                        (x0 + 0.01 * (x1 - x0), v),
                        (FONT, 14).into_font().color(&mark).pos(Pos::new(HPos::Left, VPos::Bottom)),
                    )))
                    .map_err(e)?;
            }
        }
    }
    if legend {
        chart
            .configure_series_labels()
            .position(SeriesLabelPosition::UpperRight)
            .background_style(WHITE.mix(0.85))
            .border_style(RGBColor(180, 180, 180))
            .label_font((FONT, 18))
            .draw()
            .map_err(e)?;
    }
    Ok(())
}

fn empty(root: &Area, title: &str) -> Result<()> {
    root.draw(&Text::new(
        tr_fmt!("{title}: keine darstellbaren Daten", "{title}: no data to display"),
        (40, 40),
        (FONT, 22).into_font(),
    ))
    .map_err(e)?;
    Ok(())
}

/// Farbe zu t ∈ [0, 1] aus einer Stützstellen-Farbskala.
pub fn lerp_color(stops: &[(u8, u8, u8)], t: f64) -> RGBColor {
    let t = if t.is_finite() { t.clamp(0.0, 1.0) } else { 0.0 };
    let pos = t * (stops.len() - 1) as f64;
    let i = (pos.floor() as usize).min(stops.len() - 2);
    let f = pos - i as f64;
    let (a, b) = (stops[i], stops[i + 1]);
    let m = |x: u8, y: u8| (x as f64 + (y as f64 - x as f64) * f).round() as u8;
    RGBColor(m(a.0, b.0), m(a.1, b.1), m(a.2, b.2))
}

pub const VIRIDIS: [(u8, u8, u8); 6] = [(68, 1, 84), (65, 68, 135), (42, 120, 142), (34, 168, 132), (122, 209, 81), (253, 231, 37)];
pub const DIVERGING: [(u8, u8, u8); 3] = [(59, 76, 192), (245, 245, 245), (180, 4, 38)];

/// Zellgrenzen aus Zellmitten.
fn edges(c: &[f64]) -> Vec<f64> {
    let n = c.len();
    if n == 0 {
        return vec![];
    }
    if n == 1 {
        return vec![c[0] - 0.5, c[0] + 0.5];
    }
    let mut e = Vec::with_capacity(n + 1);
    e.push(c[0] - (c[1] - c[0]) / 2.0);
    for w in c.windows(2) {
        e.push((w[0] + w[1]) / 2.0);
    }
    e.push(c[n - 1] + (c[n - 1] - c[n - 2]) / 2.0);
    e
}

#[allow(clippy::too_many_arguments)]
fn draw_heatmap(root: &Area, title: &str, x_label: &str, y_label: &str, z_label: &str, x: &[f64], y: &[f64], z: &[Vec<f64>], log_y: bool) -> Result<()> {
    if x.is_empty() || y.is_empty() || z.is_empty() {
        return empty(root, title);
    }
    let (w, _) = root.dim_in_pixel();
    let (main, bar) = root.split_horizontally(w as i32 - 130);
    // y-Zeilen ggf. log-transformieren, Zeilen mit y <= 0 entfallen
    let rows: Vec<_> = y.iter().copied().zip(z).filter(|(y, _)| y.is_finite() && (!log_y || *y > 0.0)).collect();
    let yc: Vec<f64> = rows.iter().map(|(y, _)| if log_y { y.log10() } else { *y }).collect();
    let xe = edges(x);
    let ye = edges(&yc);
    let Some((zmin, zmax)) = finite_range(rows.iter().flat_map(|(_, row)| row.iter().take(x.len()).copied())) else {
        return empty(root, title);
    };
    let zspan = if zmax > zmin { zmax - zmin } else { 1.0 };
    let (x0, x1) = (xe[0], xe[xe.len() - 1]);
    let (y0, y1) = (ye[0], ye[ye.len() - 1]);
    let xk = nice_ticks(x0, x1, 10);
    let yk = if log_y { log_ticks(y0, y1) } else { nice_ticks(y0, y1, 8) };
    let mut chart = ChartBuilder::on(&main)
        .caption(title, (FONT, 27))
        .margin(18)
        .x_label_area_size(62)
        .y_label_area_size(110)
        .build_cartesian_2d(axis(x0..x1, xk), axis(y0..y1, yk))
        .map_err(e)?;
    let yf = move |v: &f64| tick_label(*v, log_y);
    chart
        .configure_mesh()
        .disable_mesh()
        .x_desc(x_label)
        .y_desc(y_label)
        .x_label_formatter(&|v| fmt_num(*v))
        .y_label_formatter(&yf)
        .label_style((FONT, 18))
        .axis_desc_style((FONT, 20))
        .draw()
        .map_err(e)?;
    let mut cells = Vec::with_capacity(rows.len() * x.len());
    for (ri, (_, row)) in rows.iter().enumerate() {
        for (j, &v) in row.iter().take(x.len()).enumerate() {
            if v.is_finite() {
                let c = lerp_color(&VIRIDIS, (v - zmin) / zspan);
                cells.push(Rectangle::new([(xe[j], ye[ri]), (xe[j + 1], ye[ri + 1])], c.filled()));
            }
        }
    }
    chart.draw_series(cells).map_err(e)?;
    colorbar(&bar, zmin, zmax, z_label, &VIRIDIS)
}

fn colorbar(area: &Area, zmin: f64, zmax: f64, label: &str, stops: &[(u8, u8, u8)]) -> Result<()> {
    let (zmin, zmax) = if zmax > zmin { (zmin, zmax) } else { pad(zmin, zmax, 0.05) };
    let mut cb = ChartBuilder::on(area)
        .margin_top(60)
        .margin_bottom(73)
        .margin_right(10)
        .y_label_area_size(75)
        .set_label_area_size(LabelAreaPosition::Left, 0)
        .set_label_area_size(LabelAreaPosition::Right, 75)
        .build_cartesian_2d(0.0..1.0, axis(zmin..zmax, nice_ticks(zmin, zmax, 6)))
        .map_err(e)?;
    cb.configure_mesh()
        .disable_mesh()
        .disable_x_axis()
        .y_label_formatter(&|v| fmt_num(*v))
        .label_style((FONT, 13))
        .y_desc(label)
        .axis_desc_style((FONT, 14))
        .draw()
        .map_err(e)?;
    let n = 120;
    let dz = (zmax - zmin) / n as f64;
    cb.draw_series((0..n).map(|k| {
        let a = zmin + k as f64 * dz;
        Rectangle::new([(0.0, a), (1.0, a + dz)], lerp_color(stops, (k as f64 + 0.5) / n as f64).filled())
    }))
    .map_err(e)?;
    Ok(())
}

fn box_has_data(stats: &BoxStats) -> bool {
    stats.min.is_finite() && stats.max.is_finite()
}

fn draw_boxes(root: &Area, title: &str, y_label: &str, items: &[(String, BoxStats)]) -> Result<()> {
    if items.is_empty() {
        return empty(root, title);
    }
    let Some((lo, hi)) = finite_range(
        items
            .iter()
            .filter(|(_, b)| box_has_data(b))
            .flat_map(|(_, b)| [b.min, b.max, b.whisker_lo, b.whisker_hi]),
    ) else {
        return empty(root, title);
    };
    let (y0, y1) = pad(lo, hi, 0.08);
    let n = items.len();
    let names: Vec<String> = items
        .iter()
        .map(|(name, stats)| {
            if box_has_data(stats) {
                name.clone()
            } else {
                tr_fmt!("{name}: keine Daten", "{name}: no data")
            }
        })
        .collect();
    let mut chart = ChartBuilder::on(root)
        .caption(title, (FONT, 27))
        .margin(18)
        .x_label_area_size(62)
        .y_label_area_size(110)
        .build_cartesian_2d(
            axis(-0.5..n as f64 - 0.5, (0..n).map(|i| i as f64).collect()),
            axis(y0..y1, nice_ticks(y0, y1, 8)),
        )
        .map_err(e)?;
    let xf = move |v: &f64| names.get(v.round().max(0.0) as usize).cloned().unwrap_or_default();
    chart
        .configure_mesh()
        .x_label_formatter(&xf)
        .y_label_formatter(&|v| fmt_num(*v))
        .y_desc(y_label)
        .label_style((FONT, 18))
        .axis_desc_style((FONT, 20))
        .bold_line_style(RGBColor(230, 230, 230))
        .draw()
        .map_err(e)?;
    for (i, (_, b)) in items.iter().enumerate() {
        if !box_has_data(b) {
            continue;
        }
        let c = PALETTE[i % PALETTE.len()];
        let x = i as f64;
        let hw = 0.3;
        chart
            .draw_series(std::iter::once(Rectangle::new([(x - hw, b.q1), (x + hw, b.q3)], c.mix(0.35).filled())))
            .map_err(e)?;
        chart
            .draw_series(std::iter::once(Rectangle::new([(x - hw, b.q1), (x + hw, b.q3)], c.stroke_width(2))))
            .map_err(e)?;
        let lines = vec![
            vec![(x - hw, b.median), (x + hw, b.median)],
            vec![(x, b.q3), (x, b.whisker_hi)],
            vec![(x, b.q1), (x, b.whisker_lo)],
            vec![(x - hw / 2.0, b.whisker_hi), (x + hw / 2.0, b.whisker_hi)],
            vec![(x - hw / 2.0, b.whisker_lo), (x + hw / 2.0, b.whisker_lo)],
        ];
        chart
            .draw_series(lines.into_iter().map(|l| PathElement::new(l, BLACK.stroke_width(2))))
            .map_err(e)?;
        if b.mean.is_finite() {
            chart
                .draw_series(std::iter::once(TriangleMarker::new((x, b.mean), 7, RGBColor(200, 30, 30).filled())))
                .map_err(e)?;
        }
        // Ausreißerbereich (Min/Max außerhalb der Whisker)
        let out: Vec<f64> = [b.min, b.max].into_iter().filter(|v| *v < b.whisker_lo || *v > b.whisker_hi).collect();
        chart
            .draw_series(out.into_iter().map(|v| Circle::new((x, v), 4, BLACK.stroke_width(1))))
            .map_err(e)?;
    }
    Ok(())
}

fn draw_matrix(root: &Area, title: &str, labels: &[String], values: &[Vec<f64>]) -> Result<()> {
    let n = labels.len();
    if n == 0 {
        return empty(root, title);
    }
    let (w, _) = root.dim_in_pixel();
    let (main, bar) = root.split_horizontally(w as i32 - 130);
    let lx = labels.to_vec();
    let ly = labels.to_vec();
    let keys: Vec<f64> = (0..n).map(|i| i as f64).collect();
    let mut chart = ChartBuilder::on(&main)
        .caption(title, (FONT, 27))
        .margin(18)
        .x_label_area_size(62)
        .y_label_area_size(140)
        .build_cartesian_2d(axis(-0.5..n as f64 - 0.5, keys.clone()), axis(-0.5..n as f64 - 0.5, keys))
        .map_err(e)?;
    let xf = move |v: &f64| lx.get(v.round().max(0.0) as usize).cloned().unwrap_or_default();
    // Zeile 0 oben
    let yf = move |v: &f64| {
        let i = v.round() as i64;
        if i < 0 || i as usize >= n {
            String::new()
        } else {
            ly[n - 1 - i as usize].clone()
        }
    };
    chart
        .configure_mesh()
        .disable_mesh()
        .x_label_formatter(&xf)
        .y_label_formatter(&yf)
        .label_style((FONT, 14))
        .draw()
        .map_err(e)?;
    let font_size = if n <= 6 {
        18
    } else if n <= 12 {
        13
    } else {
        0
    };
    for i in 0..n {
        for j in 0..n {
            let v = values.get(i).and_then(|r| r.get(j)).copied().unwrap_or(f64::NAN);
            let yy = (n - 1 - i) as f64;
            let c = if v.is_finite() {
                lerp_color(&DIVERGING, (v + 1.0) / 2.0)
            } else {
                RGBColor(220, 220, 220)
            };
            chart
                .draw_series(std::iter::once(Rectangle::new(
                    [(j as f64 - 0.5, yy - 0.5), (j as f64 + 0.5, yy + 0.5)],
                    c.filled(),
                )))
                .map_err(e)?;
            if font_size > 0 && v.is_finite() {
                let tc = if v.abs() > 0.6 { WHITE } else { BLACK };
                chart
                    .draw_series(std::iter::once(Text::new(
                        fmt_num(v),
                        (j as f64, yy),
                        (FONT, font_size).into_font().color(&tc).pos(Pos::new(HPos::Center, VPos::Center)),
                    )))
                    .map_err(e)?;
            }
        }
    }
    colorbar(&bar, -1.0, 1.0, tr!("Korrelation", "Correlation"), &DIVERGING)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::report::model::Series;

    #[test]
    fn ticks() {
        assert_eq!(nice_ticks(0.0, 10.0, 5), vec![0.0, 2.0, 4.0, 6.0, 8.0, 10.0]);
        let t = nice_ticks(-0.013, 0.021, 6);
        assert!(t.len() >= 4 && t.len() <= 10, "{t:?}");
    }

    #[test]
    fn heatmap_handles_missing_rows_and_nonpositive_log_coordinates() {
        let spec = |y| PlotSpec::Heatmap {
            title: "Lücken".into(),
            x_label: "x".into(),
            y_label: "y".into(),
            z_label: "z".into(),
            x: vec![1.0, 2.0],
            y,
            z: vec![vec![3.0, 4.0]],
            log_y: true,
        };
        for y in [vec![0.0], vec![1.0, 2.0]] {
            assert!(render_png(&spec(y), WIDTH, HEIGHT).is_ok());
        }
    }

    #[test]
    fn renders_all_kinds() {
        let x: Vec<f64> = (0..500).map(|i| i as f64 * 0.01).collect();
        let y: Vec<f64> = x.iter().map(|v| (v * 6.0).sin()).collect();
        let specs = [
            PlotSpec::xy(
                "Zeitverlauf",
                "Zeit [s]",
                "Spannung [V]",
                vec![
                    Series::line("a", x.clone(), y.clone()),
                    Series::line("b", x.clone(), y.iter().map(|v| v * 0.5).collect()),
                ],
            )
            .with_vlines(vec![(1.0, "BPFO".into())])
            .with_hlines(vec![(0.7, "Grenze".into())]),
            PlotSpec::xy(
                "Spektrum",
                "f [Hz]",
                "A",
                vec![Series::line("s", x[1..].to_vec(), y[1..].iter().map(|v| v.abs() + 1e-3).collect())],
            )
            .log_x()
            .log_y(),
            PlotSpec::xy(
                "Balken",
                "Ordnung",
                "%",
                vec![Series::line("h", vec![2.0, 3.0, 5.0], vec![1.0, 5.0, 3.0]).with_style(SeriesStyle::Bars)],
            ),
            PlotSpec::Heatmap {
                title: "Spektrogramm".into(),
                x_label: "Zeit [s]".into(),
                y_label: "f [Hz]".into(),
                z_label: "dB".into(),
                x: (0..40).map(|i| i as f64).collect(),
                y: (0..30).map(|i| i as f64 + 1.0).collect(),
                z: (0..30).map(|i| (0..40).map(|j| (i * j) as f64).collect()).collect(),
                log_y: true,
            },
            PlotSpec::Boxes {
                title: "Boxplot".into(),
                y_label: "V".into(),
                items: vec![(
                    "a".into(),
                    BoxStats {
                        min: -3.0,
                        q1: -1.0,
                        median: 0.0,
                        q3: 1.0,
                        max: 4.0,
                        whisker_lo: -2.0,
                        whisker_hi: 2.5,
                        mean: 0.1,
                    },
                )],
            },
            PlotSpec::Matrix {
                title: "Korrelation".into(),
                labels: vec!["xl".into(), "xr".into()],
                values: vec![vec![1.0, -0.3], vec![-0.3, 1.0]],
            },
        ];
        let dir = std::env::var("SUITE_PLOT_DIR").ok();
        for (k, s) in specs.iter().enumerate() {
            let png = render_png(s, WIDTH, HEIGHT).unwrap();
            assert!(png.len() > 1000, "{}", s.title());
            assert_eq!(&png[1..4], b"PNG");
            if let Some(d) = &dir {
                std::fs::write(format!("{d}/plot{k}.png"), &png).unwrap();
            }
        }
    }
}
#[test]
fn box_plot_omits_channel_with_no_finite_samples() {
    let stats = crate::analysis::statistics::describe(&[f64::NAN], 0.95);
    let missing = stats.box_stats(&[]);
    assert!(!box_has_data(&missing));
    let zero = crate::analysis::statistics::describe(&[0.0, 0.0], 0.95).box_stats(&[0.0, 0.0]);
    assert!(box_has_data(&zero));
    let spec = PlotSpec::Boxes {
        title: "Test".into(),
        y_label: "V".into(),
        items: vec![("missing".into(), missing), ("zero".into(), zero)],
    };
    assert!(render_rgb(&spec, 440, 320).is_ok());
}
