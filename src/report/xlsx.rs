//! Excel-Export (.xlsx) mit rust_xlsxwriter:
//! * Bericht: Übersichtsblatt, je Analyse ein Blatt (Kernaussagen, Tabellen, Diagramme
//!   als Bild) und Datenblätter mit nativen Excel-Diagrammen (vollständige Spektren usw.)
//! * Datenexport: alle Kanäle eines Datensatzes mit Zeitachse.

use std::collections::HashSet;
use std::path::Path;

use anyhow::{Context, Result};
use rust_xlsxwriter::{Chart, ChartType, Color, Format, FormatAlign, FormatBorder, Image, Workbook, Worksheet, XlsxError};

use super::document::{Composed, ReportData, section_title};
use super::model::{DataBlock, Table, Value};
use crate::data::Dataset;
use crate::{APP_NAME, APP_VERSION};

const MAX_ROWS: usize = 1_048_000;
/// Native Diagramme nur bis zu dieser Punktzahl (Excel wird sonst sehr träge)
const CHART_MAX_POINTS: usize = 100_000;

struct Formats {
    title: Format,
    bold: Format,
    header: Format,
    num: Format,
    text: Format,
    note: Format,
}

impl Formats {
    fn new() -> Self {
        let border = Color::RGB(0xC8D1DE);
        Self {
            title: Format::new().set_bold().set_font_size(16).set_font_color(Color::RGB(0x1C4D85)),
            bold: Format::new().set_bold(),
            header: Format::new()
                .set_bold()
                .set_font_color(Color::White)
                .set_background_color(Color::RGB(0x1C4D85))
                .set_border(FormatBorder::Thin)
                .set_border_color(border)
                .set_text_wrap()
                .set_align(FormatAlign::VerticalCenter),
            num: Format::new()
                .set_num_format("0.0######")
                .set_border(FormatBorder::Thin)
                .set_border_color(border),
            text: Format::new().set_border(FormatBorder::Thin).set_border_color(border),
            note: Format::new().set_italic().set_font_color(Color::RGB(0x666666)),
        }
    }
}

/// Gültiger, eindeutiger Blattname (max. 31 Zeichen, ohne []:*?/\).
fn sheet_name(base: &str, used: &mut HashSet<String>) -> String {
    let clean: String = base.chars().filter(|c| !"[]:*?/\\'".contains(*c)).collect();
    let clean = clean.trim();
    let mut name: String = clean.chars().take(31).collect();
    let mut k = 2;
    while used.contains(&name.to_lowercase()) || name.is_empty() {
        let suffix = format!(" ({k})");
        name = clean.chars().take(31 - suffix.chars().count()).collect::<String>() + &suffix;
        k += 1;
    }
    used.insert(name.to_lowercase());
    name
}

fn write_value(ws: &mut Worksheet, row: u32, col: u16, v: &Value, f: &Formats) -> Result<(), XlsxError> {
    match v {
        Value::Num(x) if x.is_finite() => ws.write_number_with_format(row, col, *x, &f.num).map(|_| ()),
        Value::Num(x) => ws
            .write_string_with_format(
                row,
                col,
                if x.is_nan() {
                    "–"
                } else if *x > 0.0 {
                    "∞"
                } else {
                    "-∞"
                },
                &f.text,
            )
            .map(|_| ()),
        Value::Int(i) => ws.write_number_with_format(row, col, *i as f64, &f.text).map(|_| ()),
        Value::Text(s) => ws.write_string_with_format(row, col, s, &f.text).map(|_| ()),
        Value::Bool(b) => ws.write_string_with_format(row, col, if *b { "ja" } else { "nein" }, &f.text).map(|_| ()),
    }
}

/// Schreibt eine Tabelle ab `row`; liefert die nächste freie Zeile.
fn write_table(ws: &mut Worksheet, mut row: u32, t: &Table, f: &Formats) -> Result<u32, XlsxError> {
    if !t.title.is_empty() {
        ws.write_string_with_format(row, 0, &t.title, &f.bold)?;
        row += 1;
    }
    for (c, h) in t.headers.iter().enumerate() {
        ws.write_string_with_format(row, c as u16, h, &f.header)?;
    }
    row += 1;
    for r in t.rows.iter().take(MAX_ROWS) {
        for (c, v) in r.iter().enumerate() {
            write_value(ws, row, c as u16, v, f)?;
        }
        row += 1;
    }
    if let Some(n) = &t.note {
        ws.write_string_with_format(row, 0, n, &f.note)?;
        row += 1;
    }
    Ok(row + 1)
}

fn write_data_block(ws: &mut Worksheet, sheet: &str, b: &DataBlock, f: &Formats) -> Result<(), XlsxError> {
    ws.write_string_with_format(0, 0, &b.name, &f.title)?;
    let n = b.columns.iter().map(|c| c.1.len()).max().unwrap_or(0).min(MAX_ROWS);
    for (c, (name, vals)) in b.columns.iter().enumerate() {
        let col = c as u16;
        ws.write_string_with_format(2, col, name, &f.header)?;
        ws.set_column_width(col, 16)?;
        for (i, v) in vals.iter().take(n).enumerate() {
            if v.is_finite() {
                ws.write_number(3 + i as u32, col, *v)?;
            }
        }
    }
    ws.set_freeze_panes(3, 0)?;
    if b.chart && b.columns.len() >= 2 && (2..=CHART_MAX_POINTS).contains(&n) {
        let mut chart = Chart::new(ChartType::ScatterStraight);
        let last = 2 + n as u32;
        for (c, (name, _)) in b.columns.iter().enumerate().skip(1) {
            chart
                .add_series()
                .set_name(name.as_str())
                .set_categories((sheet, 3, 0, last, 0))
                .set_values((sheet, 3, c as u16, last, c as u16));
        }
        chart.title().set_name(b.name.as_str());
        chart.x_axis().set_name(b.columns[0].0.as_str());
        if b.columns.len() == 2 {
            chart.y_axis().set_name(b.columns[1].0.as_str());
            chart.legend().set_hidden();
        }
        if b.log_y {
            chart.y_axis().set_log_base(10);
        }
        chart.set_width(860).set_height(460);
        ws.insert_chart(2, b.columns.len() as u16 + 1, &chart)?;
    } else if b.chart && n > CHART_MAX_POINTS {
        ws.write_string_with_format(
            1,
            0,
            format!("{n} Werte – zu viele für ein natives Excel-Diagramm; siehe Bild im Analyseblatt."),
            &f.note,
        )?;
    }
    Ok(())
}

pub fn render(data: &ReportData, composed: &Composed) -> Result<Vec<u8>> {
    let f = Formats::new();
    let mut wb = Workbook::new();
    let mut used = HashSet::new();

    // Übersicht
    let overview = sheet_name("Übersicht", &mut used);
    let ws = wb.add_worksheet();
    ws.set_name(&overview)?;
    ws.set_tab_color(Color::RGB(0x1C4D85));
    let title = if data.meta.title.trim().is_empty() { "Messbericht" } else { &data.meta.title };
    ws.write_string_with_format(0, 0, title, &f.title)?;
    if !data.meta.subtitle.is_empty() {
        ws.write_string(1, 0, &data.meta.subtitle)?;
    }
    let mut row = 3;
    for (k, v) in data.meta.rows() {
        ws.write_string_with_format(row, 0, &k, &f.bold)?;
        ws.write_string(row, 1, &v)?;
        row += 1;
    }
    row += 1;
    ws.write_string_with_format(row, 0, "Blätter dieser Arbeitsmappe", &f.bold)?;
    row += 1;
    let overview_list_row = row;
    ws.set_column_width(0, 34)?;
    ws.set_column_width(1, 60)?;
    ws.write_string_with_format(
        overview_list_row + data.sections.len() as u32 + 3,
        0,
        format!("Erstellt mit {APP_NAME} {APP_VERSION} am {}", chrono::Local::now().format("%d.%m.%Y %H:%M")),
        &f.note,
    )?;
    let mut listing: Vec<(String, String)> = Vec::new();

    if !data.sources.is_empty() {
        let name = sheet_name("Datengrundlage", &mut used);
        let ws = wb.add_worksheet();
        ws.set_name(&name)?;
        let mut r = 0;
        for t in &data.sources {
            r = write_table(ws, r, t, &f)?;
        }
        ws.autofit();
        listing.push((name, "Dateien und Kanäle".into()));
    }

    for (i, sec) in data.sections.iter().enumerate() {
        let name = sheet_name(&format!("{:02} {}", i + 1, sec.title), &mut used);
        let ws = wb.add_worksheet();
        ws.set_name(&name)?;
        ws.write_string_with_format(0, 0, section_title(sec), &f.title)?;
        ws.write_string_with_format(1, 0, &sec.section, &f.note)?;
        let mut r = 3;
        for s in &sec.summary {
            ws.write_string(r, 0, format!("• {s}"))?;
            r += 1;
        }
        if !sec.summary.is_empty() {
            r += 1;
        }
        let mut max_cols = 3usize;
        for t in &sec.tables {
            max_cols = max_cols.max(t.headers.len());
            r = write_table(ws, r, t, &f)?;
        }
        for c in 0..max_cols as u16 {
            ws.set_column_width(c, if c == 0 { 36 } else { 18 })?;
        }
        // Diagramme rechts neben den Tabellen untereinander
        let img_col = max_cols as u16 + 1;
        let mut img_row = 3u32;
        for fi in &composed.section_figures[i] {
            let fig = &composed.figures[*fi];
            let scale = 760.0 / fig.width as f64;
            let img = Image::new_from_buffer(&fig.png)?.set_scale_width(scale).set_scale_height(scale);
            ws.insert_image(img_row, img_col, &img)?;
            img_row += ((fig.height as f64 * scale) / 20.0).ceil() as u32 + 2;
        }
        listing.push((name.clone(), section_title(sec)));
        for (k, b) in sec.data.iter().enumerate() {
            let dname = sheet_name(
                &format!(
                    "{:02} Daten {}",
                    i + 1,
                    if sec.data.len() > 1 {
                        format!("{} {}", k + 1, b.name)
                    } else {
                        b.name.clone()
                    }
                ),
                &mut used,
            );
            let ws = wb.add_worksheet();
            ws.set_name(&dname)?;
            write_data_block(ws, &dname, b, &f)?;
            listing.push((dname, format!("Daten: {}", b.name)));
        }
    }

    let ws = wb.worksheet_from_name(&overview)?;
    for (k, (name, desc)) in listing.iter().enumerate() {
        let r = overview_list_row + k as u32;
        ws.write_url_with_text(r, 0, format!("internal:'{name}'!A1").as_str(), name)?;
        ws.write_string(r, 1, desc)?;
    }
    Ok(wb.save_to_buffer()?)
}

pub fn export(data: &ReportData, composed: &Composed, path: &Path) -> Result<()> {
    let bytes = render(data, composed)?;
    std::fs::write(path, bytes).with_context(|| format!("Excel-Datei '{}' konnte nicht geschrieben werden", path.display()))
}

/// Exportiert alle Kanäle eines Datensatzes. Kanäle mit identischer Zeitachse teilen
/// sich eine Zeitspalte; andere bekommen eine eigene.
pub fn export_dataset(ds: &Dataset, path: &Path) -> Result<()> {
    let f = Formats::new();
    let mut wb = Workbook::new();
    let ws = wb.add_worksheet();
    ws.set_name("Messdaten")?;
    let mut col: u16 = 0;
    let mut i = 0;
    while i < ds.channels.len() {
        // Gruppe von Kanälen mit gleicher Zeitachse
        let base = &ds.channels[i];
        let mut group = vec![i];
        let mut j = i + 1;
        while j < ds.channels.len() && ds.channels[j].x == base.x && ds.channels[j].len() == base.len() {
            group.push(j);
            j += 1;
        }
        let xname = if base.x_is_time {
            "Zeit [s]".to_string()
        } else {
            format!("x [{}]", base.x_unit)
        };
        let n = base.len().min(MAX_ROWS);
        ws.write_string_with_format(0, col, &xname, &f.header)?;
        let xs = base.x_values();
        for (r, v) in xs.iter().take(n).enumerate() {
            if v.is_finite() {
                ws.write_number(1 + r as u32, col, *v)?;
            }
        }
        ws.set_column_width(col, 14)?;
        col += 1;
        for &k in &group {
            let ch = &ds.channels[k];
            ws.write_string_with_format(0, col, ch.label(), &f.header)?;
            for (r, v) in ch.values.iter().take(n).enumerate() {
                if v.is_finite() {
                    ws.write_number(1 + r as u32, col, *v)?;
                }
            }
            ws.set_column_width(col, 16)?;
            col += 1;
        }
        i = j;
    }
    ws.set_freeze_panes(1, 0)?;
    let info = wb.add_worksheet();
    info.set_name("Info")?;
    info.write_string_with_format(0, 0, "Quelle", &f.bold)?;
    info.write_string(0, 1, ds.source.display().to_string())?;
    info.write_string_with_format(1, 0, "Format", &f.bold)?;
    info.write_string(1, 1, &ds.format)?;
    for (k, n) in ds.notes.iter().enumerate() {
        info.write_string(3 + k as u32, 0, n)?;
    }
    info.set_column_width(0, 20)?;
    info.set_column_width(1, 80)?;
    wb.save(path)
        .with_context(|| format!("Excel-Datei '{}' konnte nicht geschrieben werden", path.display()))?;
    Ok(())
}
