//! Ergebnisanzeige: Kernaussagen, Tabellen (kopierbar für Excel) und Diagramme
//! eines oder mehrerer [`AnalysisOutput`]s, mit Übernahme in den Bericht.

use eframe::egui::{self, RichText};

use super::plot_view::{self, Textures};
use super::state::{AppState, LogLevel};
use crate::report::{AnalysisOutput, Table, Value, document::section_title};

pub fn show(ui: &mut egui::Ui, state: &mut AppState, textures: &mut Textures) {
    if state.results.is_empty() {
        ui.add_space(20.0);
        ui.weak("Noch keine Ergebnisse. Kanal links wählen, Parameter einstellen und auf „Berechnen“ klicken.");
        return;
    }
    let generation = state.result_generation;
    let mut add: Vec<usize> = Vec::new();
    let mut add_all = false;
    if state.results.len() > 1 && ui.button(format!("➕ Alle {} Ergebnisse in den Bericht", state.results.len())).clicked() {
        add_all = true;
    }
    for (k, r) in state.results.iter().enumerate() {
        let in_report = state.report.iter().any(|x| same(x, r));
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(section_title(r)).heading().strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if in_report {
                        ui.label(RichText::new("✔ im Bericht").color(egui::Color32::from_rgb(40, 140, 60)));
                    } else if ui.button("➕ In Bericht übernehmen").clicked() {
                        add.push(k);
                    }
                });
            });
            ui.label(RichText::new(&r.section).weak());
            for s in &r.summary {
                ui.label(format!("• {s}"));
            }
            for (i, t) in r.tables.iter().enumerate() {
                let title = if t.title.is_empty() { format!("Tabelle {}", i + 1) } else { t.title.clone() };
                egui::CollapsingHeader::new(RichText::new(format!("{title} ({} Zeilen)", t.rows.len())).strong())
                    .id_salt(format!("g{generation}-r{k}-t{i}"))
                    .default_open(i == 0 || t.rows.len() <= 12)
                    .show(ui, |ui| table_grid(ui, t, &format!("g{generation}-r{k}-grid{i}")));
            }
            for (i, p) in r.plots.iter().enumerate() {
                ui.add_space(6.0);
                plot_view::show(ui, p, &format!("g{generation}-r{k}-p{i}"), textures, 300.0);
            }
        });
        ui.add_space(8.0);
    }
    if add_all {
        add = (0..state.results.len())
            .filter(|k| !state.report.iter().any(|x| same(x, &state.results[*k])))
            .collect();
    }
    for k in add {
        let r = state.results[k].clone();
        state.log(LogLevel::Info, format!("In Bericht übernommen: {}", section_title(&r)));
        state.report.push(r);
    }
}

fn same(a: &AnalysisOutput, b: &AnalysisOutput) -> bool {
    a.title == b.title && a.channel == b.channel && a.summary == b.summary && a.tables.len() == b.tables.len()
}

pub fn table_grid(ui: &mut egui::Ui, t: &Table, id: &str) {
    const MAX: usize = 400;
    ui.horizontal(|ui| {
        if ui.small_button("📋 Kopieren (für Excel)").clicked() {
            ui.ctx().copy_text(to_tsv(t));
        }
        if let Some(n) = &t.note {
            ui.label(RichText::new(n).italics().weak());
        }
    });
    egui::ScrollArea::both()
        .id_salt(format!("{id}-scroll"))
        .max_height(320.0)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            egui::Grid::new(id).striped(true).spacing([14.0, 3.0]).show(ui, |ui| {
                for h in &t.headers {
                    ui.label(RichText::new(h).strong());
                }
                ui.end_row();
                for row in t.rows.iter().take(MAX) {
                    for v in row {
                        match v {
                            Value::Num(_) | Value::Int(_) => {
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label(v.display()));
                            }
                            _ => {
                                ui.label(v.display());
                            }
                        }
                    }
                    ui.end_row();
                }
            });
            if t.rows.len() > MAX {
                ui.weak(format!(
                    "… {} weitere Zeilen (vollständig über „Kopieren“ oder im Excel-Export)",
                    t.rows.len() - MAX
                ));
            }
        });
}

/// Tabelle als Tab-getrennter Text (Einfügen in Excel), Zahlen mit Dezimalkomma.
pub fn to_tsv(t: &Table) -> String {
    let mut s = t.headers.join("\t");
    s.push('\n');
    for r in &t.rows {
        s.push_str(&r.iter().map(|v| v.display()).collect::<Vec<_>>().join("\t"));
        s.push('\n');
    }
    s
}
