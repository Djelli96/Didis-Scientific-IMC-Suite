//! Register „Bericht“: Deckblattangaben, Inhalt und Reihenfolge der übernommenen
//! Ergebnisse, Export als PDF, Word, PowerPoint, Excel und Text.

use std::path::PathBuf;

use eframe::egui::{self, RichText};

use crate::gui::app::App;
use crate::gui::state::LogLevel;
use crate::gui::worker::Output;
use crate::report::document::{self, ReportData, ReportOptions, section_title};
use crate::report::{self, ExportFormat, Table, Value, fmt_num};

/// Datengrundlage: je geladener Datei eine Kanaltabelle.
fn sources(app: &App) -> Vec<Table> {
    let mut out = Vec::new();
    for (k, f) in app.state.files.iter().enumerate() {
        let name =
            f.ds.source
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| tr_fmt!("Datei {}", "File {}", k + 1));
        let mut t = Table::new(
            tr_fmt!("Datengrundlage: {name}", "Data source: {name}"),
            &[
                tr!("Kanal", "Channel"),
                tr!("Einheit", "Unit"),
                tr!("Werte", "Samples"),
                tr!("Abtastrate [Hz]", "Sample rate [Hz]"),
                tr!("Dauer [s]", "Duration [s]"),
                tr!("Zeiteinheit in Datei", "Time unit in source file"),
                tr!("Skalierung / Herkunft", "Scaling / origin"),
            ],
        );
        for (i, c) in f.ds.channels.iter().enumerate() {
            let r = f.reports.get(i).filter(|r| r.name == c.name);
            let origin = if c.is_derived() {
                c.comment.clone()
            } else if let Some(r) = r {
                tr_fmt!(
                    "roh × {} + {} ({})",
                    "raw × {} + {} ({})",
                    fmt_num(r.factor),
                    fmt_num(r.offset),
                    r.number_format
                )
            } else {
                "–".into()
            };
            t.push(vec![
                c.name.clone().into(),
                (if c.unit.is_empty() { "–".to_string() } else { c.unit.clone() }).into(),
                c.len().into(),
                Value::Num(c.sample_rate().unwrap_or(f64::NAN)),
                Value::Num(if c.x_is_time { c.duration() } else { f64::NAN }),
                (if c.source_x_unit.is_empty() {
                    "–".to_string()
                } else {
                    c.source_x_unit.clone()
                })
                .into(),
                origin.into(),
            ]);
        }
        let mut note = format!("{} · {}", f.ds.format, f.ds.source.display());
        if let Some(tt) = &f.ds.trigger_time {
            note.push_str(&format!(" · Trigger {tt}"));
        }
        out.push(t.with_note(note));
    }
    out
}

fn report_data(app: &App) -> ReportData {
    ReportData {
        meta: app.state.meta.clone(),
        sources: if app.state.include_sources { sources(app) } else { vec![] },
        sections: app.state.report.iter().map(|section| section.as_ref().clone()).collect(),
        options: ReportOptions {
            include_plots: app.state.include_plots,
            ..Default::default()
        },
    }
}

/// Dateiname aus dem Berichtstitel (ohne unter Windows verbotene Zeichen).
pub fn file_stem(title: &str) -> String {
    let s: String = title
        .chars()
        .map(|c| if r#"\/:*?"<>|"#.contains(c) || c.is_control() { '_' } else { c })
        .collect();
    let s = s.trim().trim_end_matches('.').to_string();
    if s.is_empty() { tr!("Bericht", "Report").into() } else { s }
}

fn export_one(app: &mut App, fmt: ExportFormat) {
    let stem = file_stem(&app.state.meta.title);
    let Some(path) = rfd::FileDialog::new()
        .set_title(tr_fmt!("{} speichern", "Save {}", fmt.name()))
        .add_filter(fmt.name(), &[fmt.extension()])
        .set_file_name(format!("{stem}.{}", fmt.extension()))
        .save_file()
    else {
        return;
    };
    // Endung erzwingen, sonst wäre das Format unbekannt
    let path = if ExportFormat::from_path(&path) == Some(fmt) {
        path
    } else {
        path.with_extension(fmt.extension())
    };
    let data = report_data(app);
    app.spawn(format!("Export {}", fmt.name()), move || {
        report::export(&data, &path)?;
        Ok(Output::Exported(path))
    });
}

fn export_all(app: &mut App) {
    let Some(dir) = rfd::FileDialog::new()
        .set_title(tr!("Ordner für alle Berichtsformate", "Folder for all report formats"))
        .pick_folder()
    else {
        return;
    };
    let stem = file_stem(&app.state.meta.title);
    let data = report_data(app);
    app.spawn(tr!("Export alle Formate", "Export all formats"), move || {
        // Diagramme nur einmal rendern und für alle Formate verwenden
        let composed = document::compose(&data)?;
        let p = |f: ExportFormat| -> PathBuf { dir.join(format!("{stem}.{}", f.extension())) };
        report::pdf::export(&data, &composed, &p(ExportFormat::Pdf))?;
        report::docx::export(&data, &composed, &p(ExportFormat::Docx))?;
        report::pptx::export(&data, &composed, &p(ExportFormat::Pptx))?;
        report::xlsx::export(&data, &composed, &p(ExportFormat::Xlsx))?;
        std::fs::write(p(ExportFormat::Text), report::to_text(&data))?;
        Ok(Output::Exported(dir))
    });
}

fn meta_field(ui: &mut egui::Ui, label: &str, v: &mut String, hint: &str) {
    ui.label(label);
    ui.add(egui::TextEdit::singleline(v).desired_width(f32::INFINITY).hint_text(hint));
    ui.end_row();
}

pub fn show(ui: &mut egui::Ui, app: &mut App) {
    egui::ScrollArea::vertical().id_salt("report-scroll").auto_shrink([false, false]).show(ui, |ui| {
        ui.heading(tr!("Bericht", "Report"));
        ui.weak(tr!(
            "Ergebnisse in den Registern mit „➕ In Bericht übernehmen“ sammeln, hier ordnen und exportieren. Microsoft Office wird dafür nicht benötigt.",
            "Use “➕ Add to report” in the analysis tabs, then arrange and export the results here. Microsoft Office is not required."
        ));
        ui.add_space(6.0);

        ui.columns(2, |cols| {
            let ui = &mut cols[0];
            ui.strong(tr!("Deckblatt", "Cover page"));
            egui::Grid::new("meta").num_columns(2).spacing([10.0, 4.0]).min_col_width(130.0).show(ui, |ui| {
                let m = &mut app.state.meta;
                meta_field(ui, tr!("Titel", "Title"), &mut m.title, tr!("Messbericht", "Measurement report"));
                meta_field(ui, tr!("Untertitel", "Subtitle"), &mut m.subtitle, tr!("z. B. Schwingungsmessung Antrieb", "e.g. Drive vibration measurements"));
                meta_field(ui, tr!("Projekt", "Project"), &mut m.project, "");
                meta_field(ui, tr!("Prüfling / Messobjekt", "Test specimen / measurement object"), &mut m.test_object, "");
                meta_field(ui, tr!("Bearbeiter", "Author"), &mut m.author, "");
                meta_field(ui, tr!("Firma / Abteilung", "Company / department"), &mut m.company, "");
                meta_field(ui, tr!("Datum", "Date"), &mut m.date, "");
                ui.label(tr!("Bemerkung", "Comment"));
                ui.add(egui::TextEdit::multiline(&mut m.comment).desired_rows(3).desired_width(f32::INFINITY));
                ui.end_row();
            });

            let ui = &mut cols[1];
            ui.strong(tr!("Optionen", "Options"));
            ui.checkbox(
                &mut app.state.include_sources,
                tr!("Datengrundlage aufnehmen (Dateien, Kanäle, Abtastraten, Skalierung)", "Include data sources (files, channels, sample rates, scaling)"),
            );
            ui.checkbox(&mut app.state.include_plots, tr!("Diagramme aufnehmen", "Include charts"));
            ui.add_space(10.0);
            ui.strong("Export");
            let empty = app.state.report.is_empty();
            if empty {
                ui.label(RichText::new(tr!("Der Bericht ist noch leer – erst Ergebnisse übernehmen.", "The report is empty. Add some results first.")).color(egui::Color32::from_rgb(200, 130, 0)));
            }
            ui.add_enabled_ui(!empty && !app.worker.busy(), |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (fmt, icon) in [(ExportFormat::Pdf, "📕"), (ExportFormat::Docx, "📘"), (ExportFormat::Pptx, "📙"), (ExportFormat::Xlsx, "📗"), (ExportFormat::Text, "📄")] {
                        if ui.button(format!("{icon} {}", fmt.name())).clicked() {
                            export_one(app, fmt);
                        }
                    }
                });
                if ui.button(RichText::new(tr!("💾 Alle Formate in einen Ordner …", "💾 Export all formats to a folder …")).strong()).clicked() {
                    export_all(app);
                }
            });
            if app.worker.busy() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.weak(tr!("läuft …", "working …"));
                });
            }
        });

        ui.add_space(10.0);
        ui.separator();
        ui.horizontal(|ui| {
            ui.strong(tr_fmt!("Inhalt ({} Abschnitte)", "Contents (sections: {})", app.state.report.len()));
            if !app.state.report.is_empty() && ui.small_button(tr!("🗑 Bericht leeren", "🗑 Clear report")).clicked() {
                app.state.report.clear();
                app.state.log(LogLevel::Info, tr!("Bericht geleert", "Report cleared"));
            }
        });
        let n = app.state.report.len();
        let mut action: Option<(usize, i32)> = None; // (Index, -1 hoch / +1 runter / 0 entfernen)
        egui::Grid::new("report-items").striped(true).num_columns(5).spacing([12.0, 4.0]).show(ui, |ui| {
            for (i, r) in app.state.report.iter().enumerate() {
                ui.label(format!("{}.", i + 1));
                ui.label(RichText::new(section_title(r)).strong());
                ui.label(RichText::new(&r.section).weak());
                ui.label(tr_fmt!("{} Tab. · {} Diagr.", "Tables: {} · Charts: {}", r.tables.len(), r.plots.len()));
                ui.horizontal(|ui| {
                    if ui.add_enabled(i > 0, egui::Button::new("⬆").small()).on_hover_text(tr!("nach oben", "move up")).clicked() {
                        action = Some((i, -1));
                    }
                    if ui.add_enabled(i + 1 < n, egui::Button::new("⬇").small()).on_hover_text(tr!("nach unten", "move down")).clicked() {
                        action = Some((i, 1));
                    }
                    if ui.small_button("✖").on_hover_text(tr!("entfernen", "remove")).clicked() {
                        action = Some((i, 0));
                    }
                });
                ui.end_row();
            }
        });
        match action {
            Some((i, 0)) => {
                app.state.report.remove(i);
            }
            Some((i, -1)) => app.state.report.swap(i, i - 1),
            Some((i, _)) => app.state.report.swap(i, i + 1),
            None => {}
        }
        if n > 0 {
            ui.add_space(6.0);
            ui.weak(tr!(
                "PDF und Word fassen Abschnitte desselben Kapitels (z. B. Schwingung) zusammen; die Kapitel erscheinen in der Reihenfolge ihres ersten Abschnitts.",
                "PDF and Word group sections by chapter (e.g. Vibration), in the order each chapter first appears."
            ));
            egui::CollapsingHeader::new(tr!("Textvorschau", "Text preview")).id_salt("report-preview").show(ui, |ui| {
                let text = report::to_text(&report_data(app));
                egui::ScrollArea::vertical().id_salt("report-preview-scroll").max_height(400.0).show(ui, |ui| {
                    ui.label(RichText::new(text).monospace());
                });
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::file_stem;

    #[test]
    fn stems() {
        assert_eq!(file_stem("Messung A/B: Lager?"), "Messung A_B_ Lager_");
        assert_eq!(file_stem("  "), "Bericht");
        assert_eq!(file_stem("Bericht."), "Bericht");
    }
}
