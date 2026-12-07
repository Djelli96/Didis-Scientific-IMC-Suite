//! Gemeinsame Logik für CSV und Excel: Kopfzeile, Einheitenzeile und Datenbereich
//! in einem Zellraster erkennen.

use crate::data::RawTable;

#[derive(Clone, Debug, PartialEq)]
pub enum Cell {
    Num(f64),
    Text(String),
    Empty,
}

impl Cell {
    fn is_num(&self) -> bool {
        matches!(self, Cell::Num(_))
    }
    fn text(&self) -> String {
        match self {
            Cell::Num(v) => v.to_string(),
            Cell::Text(s) => s.clone(),
            Cell::Empty => String::new(),
        }
    }
}

/// Wandelt ein Zellraster in eine [`RawTable`] um.
pub fn grid_to_table(grid: &[Vec<Cell>]) -> anyhow::Result<RawTable> {
    let is_numeric_row = |row: &Vec<Cell>| {
        let n_num = row.iter().filter(|c| c.is_num()).count();
        let n_filled = row.iter().filter(|c| !matches!(c, Cell::Empty)).count();
        n_num > 0 && n_num * 2 >= n_filled
    };

    // Datenbeginn: erste Zeile, ab der mehrere Zeilen in Folge numerisch sind
    let data_start = (0..grid.len())
        .find(|&r| {
            let end = (r + 5).min(grid.len());
            grid[r..end].iter().all(is_numeric_row)
        })
        .ok_or_else(|| anyhow::anyhow!("Kein numerischer Datenbereich gefunden"))?;

    // Spaltenanzahl = häufigste Anzahl numerischer Zellen im Datenbereich
    let width = {
        let mut counts = std::collections::HashMap::new();
        for row in grid[data_start..].iter().take(500).filter(|r| is_numeric_row(r)) {
            let last = row.iter().rposition(|c| !matches!(c, Cell::Empty)).map(|p| p + 1).unwrap_or(0);
            *counts.entry(last).or_insert(0usize) += 1;
        }
        counts.into_iter().max_by_key(|&(w, c)| (c, w)).map(|(w, _)| w).unwrap_or(0)
    };
    anyhow::ensure!(width > 0, "Keine Spalten erkannt");

    // Kopf- und Einheitenzeile oberhalb des Datenbereichs
    let text_rows: Vec<usize> = (0..data_start)
        .rev()
        .filter(|&r| grid[r].iter().any(|c| matches!(c, Cell::Text(_))))
        .take(2)
        .collect();
    let (header_row, unit_row) = match text_rows.as_slice() {
        [a, b, ..] if looks_like_unit_row(&grid[*a]) => (Some(*b), Some(*a)),
        [a, ..] => (Some(*a), None),
        [] => (None, None),
    };

    let mut headers = Vec::with_capacity(width);
    let mut units = Vec::with_capacity(width);
    for c in 0..width {
        let raw = header_row.and_then(|r| grid[r].get(c)).map(|c| c.text()).unwrap_or_default();
        let raw = raw.trim().trim_matches('"').trim().to_string();
        let name = if raw.is_empty() { format!("Spalte {}", c + 1) } else { raw };
        let mut unit = unit_row
            .and_then(|r| grid[r].get(c))
            .map(|c| c.text().trim().trim_matches(|ch| matches!(ch, '[' | ']' | '(' | ')' | '"')).trim().to_string())
            .unwrap_or_default();
        if unit.is_empty() {
            unit = bracket_unit(&name).unwrap_or_default();
        }
        headers.push(name);
        units.push(unit);
    }
    // Doppelte Spaltennamen eindeutig machen
    for i in 0..headers.len() {
        let dup = headers[..i].iter().filter(|h| **h == headers[i]).count();
        if dup > 0 {
            headers[i] = format!("{} ({})", headers[i], dup + 1);
        }
    }

    let mut columns = vec![Vec::with_capacity(grid.len() - data_start); width];
    for row in &grid[data_start..] {
        if row.iter().all(|c| matches!(c, Cell::Empty)) {
            continue;
        }
        for (c, col) in columns.iter_mut().enumerate() {
            col.push(match row.get(c) {
                Some(Cell::Num(v)) => *v,
                _ => f64::NAN,
            });
        }
    }

    // Reine Textspalten entfernen
    let mut notes = Vec::new();
    let keep: Vec<bool> = columns.iter().map(|c| c.iter().any(|v| v.is_finite())).collect();
    let mut t = RawTable::default();
    for i in 0..width {
        if keep[i] {
            t.headers.push(headers[i].clone());
            t.units.push(units[i].clone());
            t.columns.push(std::mem::take(&mut columns[i]));
        } else {
            notes.push(format!("Spalte '{}' enthält keine Zahlen und wurde ausgelassen.", headers[i]));
        }
    }
    if data_start > 0 {
        notes.push(format!("{} Kopfzeile(n) erkannt, Daten ab Zeile {}.", data_start, data_start + 1));
    }
    t.notes = notes;
    Ok(t)
}

fn looks_like_unit_row(row: &[Cell]) -> bool {
    let texts: Vec<String> = row
        .iter()
        .filter_map(|c| if let Cell::Text(s) = c { Some(s.trim().to_string()) } else { None })
        .collect();
    !texts.is_empty()
        && texts
            .iter()
            .all(|s| s.len() <= 10 && (s.starts_with('[') || s.chars().all(|c| c.is_alphabetic() || "/^²³µ%°*·-1234".contains(c))))
        && texts.iter().any(|s| {
            let t = s.trim_matches(|c| c == '[' || c == ']');
            crate::data::units::time_unit_to_seconds(t).is_some()
                || crate::data::units::si_prefix_split(t).is_some()
                || matches!(t, "g" | "°C" | "%" | "mm/s" | "rpm" | "1/min")
                || s.starts_with('[')
        })
}

fn bracket_unit(header: &str) -> Option<String> {
    let a = header.find('[')?;
    let b = header.rfind(']')?;
    (b > a + 1).then(|| header[a + 1..b].trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> Cell {
        Cell::Text(s.into())
    }

    #[test]
    fn header_and_units() {
        let g = vec![
            vec![t("Messung 1")],
            vec![t("Zeit"), t("xl"), t("xr")],
            vec![t("s"), t("V"), t("V")],
            vec![Cell::Num(0.0), Cell::Num(1.0), Cell::Num(2.0)],
            vec![Cell::Num(0.1), Cell::Num(1.5), Cell::Num(2.5)],
        ];
        let tab = grid_to_table(&g).unwrap();
        assert_eq!(tab.headers, ["Zeit", "xl", "xr"]);
        assert_eq!(tab.units, ["s", "V", "V"]);
        assert_eq!(tab.columns[1], vec![1.0, 1.5]);
    }
}
