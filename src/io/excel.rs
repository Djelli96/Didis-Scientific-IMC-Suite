//! Excel-/ODS-Import (erstes Tabellenblatt mit Daten).

use std::path::Path;

use calamine::{Data, Reader, open_workbook_auto};

use super::tabular::{Cell, grid_to_table};
use super::text::parse_num;
use crate::data::RawTable;

pub fn read_excel(path: &Path) -> anyhow::Result<RawTable> {
    let mut wb =
        open_workbook_auto(path).map_err(|e| anyhow::anyhow!(tr_fmt!("Excel-Datei kann nicht geöffnet werden: {e}", "Could not open Excel file: {e}")))?;
    let sheets = wb.sheet_names().to_vec();
    let mut last_err = anyhow::anyhow!(tr!("Arbeitsmappe enthält keine Tabellenblätter", "The workbook has no worksheets"));
    for name in sheets {
        let range = match wb.worksheet_range(&name) {
            Ok(r) => r,
            Err(e) => {
                last_err = anyhow::anyhow!(tr_fmt!("Blatt '{name}': {e}", "Sheet '{name}': {e}"));
                continue;
            }
        };
        let grid: Vec<Vec<Cell>> = range
            .rows()
            .map(|row| {
                row.iter()
                    .map(|c| match c {
                        Data::Float(v) => Cell::Num(*v),
                        Data::Int(v) => Cell::Num(*v as f64),
                        Data::Bool(b) => Cell::Num(if *b { 1.0 } else { 0.0 }),
                        Data::String(s) => parse_num(s, ',')
                            .or_else(|| parse_num(s, '.'))
                            .map(Cell::Num)
                            .unwrap_or_else(|| Cell::Text(s.clone())),
                        Data::DateTime(d) => Cell::Num(d.as_f64()),
                        Data::Empty => Cell::Empty,
                        other => Cell::Text(other.to_string()),
                    })
                    .collect()
            })
            .collect();
        match grid_to_table(&grid) {
            Ok(mut t) => {
                t.source = path.to_path_buf();
                t.format = "Excel".into();
                t.notes.insert(0, tr_fmt!("Tabellenblatt '{name}' gelesen.", "Read worksheet '{name}'."));
                return Ok(t);
            }
            Err(e) => last_err = anyhow::anyhow!(tr_fmt!("Blatt '{name}': {e}", "Sheet '{name}': {e}")),
        }
    }
    Err(last_err)
}
