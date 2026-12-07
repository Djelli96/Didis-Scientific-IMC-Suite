//! Register „Daten“: Dateiinformation, Kanalübersicht (mit imc-Details wie dx,
//! Zeiteinheit, Skalierung), Zeitspalten-Einstellung für Tabellen und Vorschau.

use std::sync::Arc;

use eframe::egui::{self, RichText};
use egui_plot::{Legend, Line, Plot, PlotPoints};

use super::no_data;
use crate::dsp::decimate_minmax;
use crate::gui::app::App;
use crate::gui::state::LogLevel;
use crate::gui::worker::Output;
use crate::report::fmt_num;

const TIME_UNITS: [(&str, f64); 6] = [("s", 1.0), ("ms", 1e-3), ("µs", 1e-6), ("ns", 1e-9), ("min", 60.0), ("h", 3600.0)];

pub fn show(ui: &mut egui::Ui, app: &mut App) {
    let Some(active) = app.state.active else {
        no_data(ui, app);
        return;
    };
    egui::ScrollArea::vertical().id_salt("data-scroll").auto_shrink([false, false]).show(ui, |ui| {
        let ds = app.state.files[active].ds.clone();
        ui.heading(ds.source.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default());
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("Format: {}", ds.format)).weak());
            if let Some(t) = &ds.trigger_time {
                ui.separator();
                ui.label(RichText::new(format!("Trigger: {t}")).weak());
            }
            ui.separator();
            ui.label(RichText::new(ds.source.display().to_string()).weak());
        });

        // Tabellenimport: Zeitspalte und -einheit wählbar
        let data = &mut app.state.files[active];
        let rebuilt = data.table.as_ref().and_then(|table| {
            ui.add_space(6.0);
            egui::Frame::group(ui.style())
                .show(ui, |ui| {
                    ui.strong(tr!("Zeitachse der Tabelle", "Table time axis"));
                    ui.weak(tr!(
                        "Hier liegt bei Text-/Excel-Dateien die häufigste Fehlerquelle: Zeitspalte und ihre Einheit (s oder ms) prüfen!",
                        "For text and Excel files, double-check the time column and its unit (s or ms)."
                    ));
                    let cfg = &mut data.table_cfg;
                    let mut apply = false;
                    ui.horizontal_wrapped(|ui| {
                        ui.label(tr!("Zeitspalte", "Time column"));
                        let sel = cfg
                            .time_column
                            .and_then(|c| table.headers.get(c).cloned())
                            .unwrap_or_else(|| tr!("– keine (feste Abtastrate) –", "– none (fixed sample rate) –").into());
                        egui::ComboBox::from_id_salt("timecol").selected_text(sel).show_ui(ui, |ui| {
                            ui.selectable_value(&mut cfg.time_column, None, tr!("– keine (feste Abtastrate) –", "– none (fixed sample rate) –"));
                            for (i, h) in table.headers.iter().enumerate() {
                                let u = table.units.get(i).filter(|u| !u.is_empty()).map(|u| format!(" [{u}]")).unwrap_or_default();
                                ui.selectable_value(&mut cfg.time_column, Some(i), format!("{h}{u}"));
                            }
                        });
                        if cfg.time_column.is_some() {
                            ui.label(tr!("Einheit der Zeitspalte", "Time column unit"));
                            let cur = TIME_UNITS
                                .iter()
                                .find(|(_, f)| (*f - cfg.time_unit_seconds).abs() < 1e-15)
                                .map(|u| u.0)
                                .unwrap_or("?");
                            egui::ComboBox::from_id_salt("timeunit").selected_text(cur).show_ui(ui, |ui| {
                                for (n, f) in TIME_UNITS {
                                    ui.selectable_value(&mut cfg.time_unit_seconds, f, n);
                                }
                            });
                        } else {
                            ui.label(tr!("Abtastrate", "Sample rate"));
                            ui.add(egui::DragValue::new(&mut cfg.fallback_rate).range(0.001..=1e9).speed(10.0));
                            ui.label("Hz");
                        }
                        if ui.button(tr!("Übernehmen", "Apply")).clicked() {
                            apply = true;
                        }
                    });
                    apply.then(|| table.to_dataset(cfg))
                })
                .inner
        });
        let ds = match rebuilt {
            Some(Ok(mut rebuilt)) => {
                rebuilt.source = ds.source.clone();
                let ds = Arc::new(rebuilt);
                data.ds = ds.clone();
                data.revision = Arc::new(());
                app.state.sync_selection();
                app.state.log(LogLevel::Info, tr!("Zeitachse neu berechnet", "Time axis recalculated"));
                ds
            }
            Some(Err(e)) => {
                app.state.log(LogLevel::Error, format!("{e:#}"));
                ds
            }
            None => ds,
        };

        ui.add_space(6.0);
        ui.strong(tr_fmt!("Kanäle ({})", "Channels ({})", ds.channels.len()));
        let reports = app.state.files[active].reports.clone();
        egui::ScrollArea::horizontal().id_salt("chgrid-scroll").show(ui, |ui| {
            egui::Grid::new("channels").striped(true).spacing([16.0, 4.0]).show(ui, |ui| {
                for h in [
                    tr!("Kanal", "Channel"),
                    tr!("Einheit", "Unit"),
                    tr!("Werte", "Samples"),
                    tr!("Abtastrate", "Sample rate"),
                    tr!("Dauer / x-Spanne", "Duration / x span"),
                    "Start",
                    tr!("Zeiteinheit (Datei)", "Time unit (file)"),
                    tr!("dx (Datei)", "dx (file)"),
                    tr!("Faktor", "Factor"),
                    "Offset",
                    tr!("Zahlenformat", "Number format"),
                    "Min",
                    "Max",
                ] {
                    ui.label(RichText::new(h).strong());
                }
                ui.end_row();
                for (i, ch) in ds.channels.iter().enumerate() {
                    let r = reports.get(i).filter(|r| r.name == ch.name);
                    let (mn, mx) = ch
                        .values
                        .iter()
                        .filter(|v| v.is_finite())
                        .fold((f64::INFINITY, f64::NEG_INFINITY), |a, v| (a.0.min(*v), a.1.max(*v)));
                    ui.label(&ch.name).on_hover_text(&ch.comment);
                    ui.label(&ch.unit);
                    ui.label(ch.len().to_string());
                    ui.label(ch.sample_rate().map(|f| format!("{} Hz", fmt_num(f))).unwrap_or_else(|| "–".into()));
                    ui.label(format!("{} {}", fmt_num(ch.duration()), ch.x_unit));
                    ui.label(format!("{} {}", fmt_num(ch.x_at(0)), ch.x_unit));
                    ui.label(if ch.source_x_unit.is_empty() {
                        "–".to_string()
                    } else {
                        ch.source_x_unit.clone()
                    });
                    ui.label(
                        r.map(|r| fmt_num(r.dx_file))
                            .unwrap_or_else(|| ch.dx().map(fmt_num).unwrap_or_else(|| "–".into())),
                    );
                    ui.label(r.map(|r| fmt_num(r.factor)).unwrap_or_else(|| "–".into()));
                    ui.label(r.map(|r| fmt_num(r.offset)).unwrap_or_else(|| "–".into()));
                    ui.label(r.map(|r| r.number_format.clone()).unwrap_or_else(|| "–".into()));
                    ui.label(fmt_num(mn));
                    ui.label(fmt_num(mx));
                    ui.end_row();
                }
            });
        });
        let irregular: Vec<&str> = ds
            .channels
            .iter()
            .filter(|c| c.sampling_irregularity() > 0.01)
            .map(|c| c.name.as_str())
            .collect();
        if !irregular.is_empty() {
            ui.label(
                RichText::new(tr_fmt!(
                    "⚠ Ungleichmäßige Abtastung (> 1 % Abweichung): {} – Spektren nutzen die mittlere Abtastrate.",
                    "⚠ Irregular sampling (> 1% deviation): {} – spectra use the estimated sample rate.",
                    irregular.join(", ")
                ))
                .color(egui::Color32::from_rgb(200, 130, 0)),
            );
        }
        if !ds.notes.is_empty() {
            egui::CollapsingHeader::new(tr_fmt!("Import-Hinweise ({})", "Import notes ({})", ds.notes.len()))
                .id_salt("notes")
                .show(ui, |ui| {
                    for n in &ds.notes {
                        ui.label(format!("• {n}"));
                    }
                });
        }
        ui.horizontal(|ui| {
            if ui
                .button(tr!("💾 Messdaten als Excel speichern …", "💾 Save measurements as Excel …"))
                .clicked()
                && let Some(p) = rfd::FileDialog::new()
                    .set_title(tr!("Messdaten speichern", "Save measurements"))
                    .add_filter("Excel", &["xlsx"])
                    .set_file_name(tr!("Messdaten.xlsx", "Measurements.xlsx"))
                    .save_file()
            {
                let ds2 = ds.clone();
                app.spawn(tr!("Messdaten exportieren", "Export measurements"), move || {
                    crate::report::xlsx::export_dataset(&ds2, &p)?;
                    Ok(Output::Exported(p))
                });
            }
            let has_derived = ds.channels.iter().any(crate::data::Channel::is_derived);
            if has_derived && ui.button(tr!("🗑 Berechnete Kanäle entfernen", "🗑 Remove derived channels")).clicked() {
                let data = &mut app.state.files[active];
                data.revision = Arc::new(());
                let ds_mut = Arc::make_mut(&mut data.ds);
                ds_mut.channels.retain(|c| !c.is_derived());
                app.state.sync_selection();
            }
        });

        // Vorschau der ausgewählten Kanäle (Hauptkanal, wenn nichts angehakt)
        ui.add_space(8.0);
        let idx = app.state.checked_indices();
        ui.strong(tr!("Vorschau", "Preview"));
        ui.weak(tr!(
            "Ausgewählte Kanäle (links anhaken) bzw. Hauptkanal; Mausrad = Zoom, Ziehen = Verschieben, Doppelklick = Zurücksetzen.",
            "Shows the channels selected on the left, or the primary channel. Scroll to zoom, drag to pan, double-click to reset."
        ));
        for (k, i) in idx.iter().enumerate().take(8) {
            let Some(ch) = ds.channels.get(*i) else { continue };
            let x = ch.x_values();
            let (xs, ys) = decimate_minmax(&x, &ch.values, 6000);
            let pts: Vec<[f64; 2]> = xs
                .iter()
                .zip(&ys)
                .filter(|(a, b)| a.is_finite() && b.is_finite())
                .map(|(a, b)| [*a, *b])
                .collect();
            Plot::new(format!("preview-{active}-{i}"))
                .height(if idx.len() == 1 { 380.0 } else { 200.0 })
                .legend(Legend::default())
                .x_axis_label(if ch.x_is_time {
                    tr!("Zeit [s]", "Time [s]").to_string()
                } else {
                    format!("x [{}]", ch.x_unit)
                })
                .y_axis_label(ch.label())
                .link_axis(egui::Id::unique("preview-link"), [true, false])
                .x_axis_formatter(|m, _| fmt_num(m.value))
                .y_axis_formatter(|m, _| fmt_num(m.value))
                .show(ui, |pu| pu.line(Line::new(ch.label(), PlotPoints::from(pts)).width(1.2)));
            if k + 1 < idx.len() {
                ui.add_space(4.0);
            }
        }
    });
}
