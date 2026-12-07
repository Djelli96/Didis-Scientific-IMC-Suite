//! Hauptfenster: Werkzeugleiste, Datei-/Kanal-Leiste, Register und Statuszeile.

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;
use eframe::egui::{self, RichText};

use super::plot_view::Textures;
use super::state::{AppState, LoadedData, LogLevel, Tab};
use super::tabs;
use super::worker::{Output, Worker};
use crate::analysis::quantity;
use crate::io::{self, Loaded};
use crate::locale::Language;
use crate::report::{AnalysisOutput, fmt_num};
use crate::{APP_NAME, APP_VERSION};

pub struct App {
    pub state: AppState,
    pub worker: Worker,
    pub textures: Textures,
    pub ctx: egui::Context,
    show_log: bool,
    pub(super) showcase: Option<super::showcase::Showcase>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        Language::from_env().set();
        let ctx = cc.egui_ctx.clone();
        ctx.global_style_mut(|s| {
            s.spacing.item_spacing = egui::vec2(8.0, 5.0);
            s.spacing.button_padding = egui::vec2(8.0, 3.0);
        });
        let mut state = AppState::default();
        state.log(
            LogLevel::Info,
            tr_fmt!(
                "{APP_NAME} {APP_VERSION} gestartet. Datei öffnen oder hierher ziehen.",
                "{APP_NAME} {APP_VERSION} started. Open a file or drop it here."
            ),
        );
        Self {
            state,
            worker: Worker::default(),
            textures: Textures::default(),
            ctx,
            show_log: false,
            showcase: super::showcase::Showcase::from_env(),
        }
    }

    /// Startet eine Analyse im Hintergrund; Ergebnis erscheint im Ergebnisbereich.
    pub fn analyze(&mut self, title: impl Into<String>, job: impl FnOnce() -> Result<Vec<AnalysisOutput>> + Send + 'static) {
        self.worker.spawn(&self.ctx, title, move || job().map(Output::Results));
    }

    pub fn spawn(&mut self, title: impl Into<String>, job: impl FnOnce() -> Result<Output> + Send + 'static) {
        self.worker.spawn(&self.ctx, title, job);
    }

    pub fn open_dialog(&mut self) {
        if let Some(paths) = rfd::FileDialog::new()
            .set_title(tr!("Messdaten öffnen", "Open measurement data"))
            .add_filter(
                tr!("Alle unterstützten", "All supported files"),
                &["raw", "dat", "csv", "txt", "tsv", "asc", "xlsx", "xlsm", "xls", "ods"],
            )
            .add_filter("imc-RAW", &["raw", "dat"])
            .add_filter("Text/CSV", &["csv", "txt", "tsv", "asc"])
            .add_filter("Excel", &["xlsx", "xlsm", "xls", "ods"])
            .pick_files()
        {
            for p in paths {
                self.load_path(p);
            }
        }
    }

    pub fn load_path(&mut self, path: PathBuf) {
        let name = path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        self.spawn(tr_fmt!("Lade {name}", "Loading {name}"), move || {
            let data = match io::load(&path)? {
                Loaded::Dataset(ds, reports) => LoadedData {
                    ds: Arc::new(ds),
                    revision: Arc::new(()),
                    reports,
                    table: None,
                    table_cfg: Default::default(),
                },
                Loaded::Table(t) => {
                    let mut cfg = t.suggest_config();
                    let ds = match t.to_dataset(&cfg) {
                        Err(error) if cfg.time_column.is_some() => {
                            cfg.time_column = None;
                            let mut ds = t.to_dataset(&cfg).map_err(|_| error)?;
                            ds.notes.push(
                                tr!(
                                    "Warnung: Die vorgeschlagene Zeitspalte ergab keine auswertbaren Kanäle. Bitte die Zeitachse prüfen.",
                                    "Warning: The suggested time column produced no usable channels. Check the time axis."
                                )
                                .into(),
                            );
                            ds
                        }
                        result => result?,
                    };
                    LoadedData {
                        ds: Arc::new(ds),
                        revision: Arc::new(()),
                        reports: vec![],
                        table: Some(t),
                        table_cfg: cfg,
                    }
                }
            };
            Ok(Output::Loaded(Box::new(data)))
        });
    }

    pub fn load_demo(&mut self) {
        let path = std::env::temp_dir().join("Didi_Demo_Pruefstand.raw");
        match std::fs::write(&path, crate::demo::demo_raw()) {
            Ok(()) => self.load_path(path),
            Err(e) => self.state.log(
                LogLevel::Error,
                tr_fmt!("Beispieldatei konnte nicht geschrieben werden: {e}", "Could not write the sample file: {e}"),
            ),
        }
    }

    fn handle_finished(&mut self) {
        for f in self.worker.poll() {
            let took = if f.seconds >= 0.5 {
                format!(" ({} s)", fmt_num((f.seconds * 10.0).round() / 10.0))
            } else {
                String::new()
            };
            match f.result {
                Ok(Output::Results(r)) => {
                    let n = r.len();
                    self.state.set_results(r);
                    self.textures.clear();
                    self.state.log(
                        LogLevel::Info,
                        tr_fmt!(
                            "{} fertig{took} – {n} {}",
                            "{} finished{took} – {n} {}",
                            f.title,
                            if n == 1 { tr!("Ergebnis", "result") } else { tr!("Ergebnisse", "results") }
                        ),
                    );
                }
                Ok(Output::Loaded(d)) => {
                    let ds = &d.ds;
                    self.state.log(
                        LogLevel::Info,
                        tr_fmt!(
                            "Geladen{took}: {} – {} ({} {})",
                            "Loaded{took}: {} – {} ({} {})",
                            ds.source.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(),
                            ds.format,
                            ds.channels.len(),
                            if ds.channels.len() == 1 {
                                tr!("Kanal", "channel")
                            } else {
                                tr!("Kanäle", "channels")
                            }
                        ),
                    );
                    for n in ds.notes.iter().filter(|n| {
                        ["Warn", "Achtung", "übersprungen", "angenommen", "skipped", "assumed"]
                            .iter()
                            .any(|marker| n.contains(marker))
                    }) {
                        self.state.log(LogLevel::Warn, n.clone());
                    }
                    self.state.files.push(*d);
                    self.state.active = Some(self.state.files.len() - 1);
                    self.state.primary = 0;
                    self.state.secondary = 1;
                    self.state.checked.clear();
                    self.state.sync_selection();
                    self.state.tab = Tab::Data;
                }
                Ok(Output::NewChannel { revision, channel, result }) => {
                    let name = channel.name.clone();
                    if !self.state.append_channel(&revision, channel) {
                        self.state.log(
                            LogLevel::Warn,
                            tr_fmt!(
                                "{}: Quelldaten wurden geschlossen oder geändert",
                                "{}: source data was closed or changed",
                                f.title
                            ),
                        );
                        continue;
                    }
                    self.state
                        .log(LogLevel::Info, tr_fmt!("Neuer Kanal „{name}“ angelegt{took}", "Created channel “{name}”{took}"));
                    if let Some(r) = result {
                        self.state.set_results(vec![r]);
                        self.textures.clear();
                    }
                }
                Ok(Output::Exported(p)) => {
                    self.state.log(LogLevel::Info, tr_fmt!("Gespeichert{took}: {}", "Saved{took}: {}", p.display()));
                }
                Err(e) => self.state.log(LogLevel::Error, format!("{}: {e:#}", f.title)),
            }
        }
    }

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new(APP_NAME).strong().size(17.0).color(egui::Color32::from_rgb(40, 100, 170)));
            ui.separator();
            if ui
                .button(tr!("📂 Öffnen …", "📂 Open …"))
                .on_hover_text(tr!(
                    "imc-RAW, CSV/TXT oder Excel (auch per Drag & Drop)",
                    "imc RAW, CSV/TXT, or Excel (drag and drop also supported)"
                ))
                .clicked()
            {
                self.open_dialog();
            }
            if ui
                .button(tr!("🧪 Beispieldatei", "🧪 Sample file"))
                .on_hover_text(tr!(
                    "Erzeugt eine Demo-Messung (Lager, Netz, DMS, Temperatur) als imc-RAW und lädt sie",
                    "Creates and loads demo data (bearing, mains, strain gauge, temperature) as an imc RAW file"
                ))
                .clicked()
            {
                self.load_demo();
            }
            ui.separator();
            let n = self.state.report.len();
            if ui.button(tr_fmt!("📄 Bericht ({n})", "📄 Report ({n})")).clicked() {
                self.state.tab = Tab::Report;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                egui::widgets::global_theme_preference_buttons(ui);
                ui.weak(format!("v{APP_VERSION}"));
                self.language_picker(ui);
            });
        });
    }

    fn language_picker(&mut self, ui: &mut egui::Ui) {
        let current = Language::current();
        let mut selected = current;
        egui::ComboBox::from_id_salt("language")
            .selected_text(tr!("Deutsch", "English"))
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut selected, Language::German, "Deutsch");
                ui.selectable_value(&mut selected, Language::English, "English");
            })
            .response
            .on_hover_text(tr!("Sprache", "Language"));
        if selected != current {
            let uses_default_title = self.state.meta.title == tr!("Messbericht", "Measurement report");
            let uses_default_channel_name = self.state.p.calc_name == tr!("Rechenkanal", "Calculated channel");
            let default_calibration_name = tr!("Kalibrierung Sensor", "Sensor calibration");
            selected.set();
            if uses_default_title {
                self.state.meta.title = tr!("Messbericht", "Measurement report").into();
            }
            if uses_default_channel_name {
                self.state.p.calc_name = tr!("Rechenkanal", "Calculated channel").into();
            }
            for entry in &mut self.state.p.type_b {
                if entry.name == default_calibration_name {
                    entry.name = tr!("Kalibrierung Sensor", "Sensor calibration").into();
                }
            }
            self.state.log(
                LogLevel::Info,
                tr!(
                    "Sprache geändert. Vorhandene Ergebnisse behalten ihre Sprache.",
                    "Language changed. Existing results keep their original language."
                ),
            );
        }
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if self.worker.busy() {
                ui.spinner();
                ui.label(self.worker.running.join(" · "));
                ui.separator();
            }
            if let Some(l) = self.state.log.last() {
                let c = match l.level {
                    LogLevel::Info => ui.visuals().text_color(),
                    LogLevel::Warn => egui::Color32::from_rgb(200, 140, 0),
                    LogLevel::Error => egui::Color32::from_rgb(210, 50, 50),
                };
                ui.label(RichText::new(format!("{}  {}", l.time, l.text)).color(c));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.toggle_value(&mut self.show_log, tr!("Protokoll", "Log"));
            });
        });
        if self.show_log {
            egui::ScrollArea::vertical().max_height(160.0).stick_to_bottom(true).show(ui, |ui| {
                for l in &self.state.log {
                    let c = match l.level {
                        LogLevel::Info => ui.visuals().weak_text_color(),
                        LogLevel::Warn => egui::Color32::from_rgb(200, 140, 0),
                        LogLevel::Error => egui::Color32::from_rgb(210, 50, 50),
                    };
                    ui.label(RichText::new(format!("{}  {}", l.time, l.text)).color(c).monospace());
                }
            });
        }
    }

    fn side_panel(&mut self, ui: &mut egui::Ui) {
        let st = &mut self.state;
        ui.heading(tr!("Dateien", "Files"));
        if st.files.is_empty() {
            ui.weak(tr!("Keine Datei geladen.", "No file loaded."));
        }
        let mut close: Option<usize> = None;
        for (i, f) in st.files.iter().enumerate() {
            let name =
                f.ds.source
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| tr_fmt!("Datei {}", "File {}", i + 1));
            ui.horizontal(|ui| {
                if ui
                    .selectable_label(st.active == Some(i), &name)
                    .on_hover_text(f.ds.source.display().to_string())
                    .clicked()
                    && st.active != Some(i)
                {
                    st.active = Some(i);
                    st.primary = 0;
                    st.secondary = 1;
                    st.checked.clear();
                }
                if ui.small_button("✖").on_hover_text(tr!("Datei schließen", "Close file")).clicked() {
                    close = Some(i);
                }
            });
        }
        if let Some(i) = close {
            st.close_file(i);
        }
        st.sync_selection();
        let names = st.channel_names();
        if names.is_empty() {
            return;
        }
        ui.separator();
        ui.heading(tr!("Kanäle", "Channels"));
        ui.label(tr!("Hauptkanal", "Primary channel"));
        egui::ComboBox::from_id_salt("primary")
            .width(ui.available_width() - 8.0)
            .selected_text(names.get(st.primary).cloned().unwrap_or_default())
            .show_ui(ui, |ui| {
                for (i, n) in names.iter().enumerate() {
                    ui.selectable_value(&mut st.primary, i, n);
                }
            });
        ui.label(tr!("Zweitkanal (Strom, Tacho, Korrelation)", "Secondary channel (current, tacho, correlation)"));
        egui::ComboBox::from_id_salt("secondary")
            .width(ui.available_width() - 8.0)
            .selected_text(names.get(st.secondary).cloned().unwrap_or_default())
            .show_ui(ui, |ui| {
                for (i, n) in names.iter().enumerate() {
                    ui.selectable_value(&mut st.secondary, i, n);
                }
            });
        if let Some(d) = st.active_data()
            && let Some(ch) = d.ds.channels.get(st.primary)
        {
            let q = quantity::quantity(&ch.unit);
            let fs = ch.sample_rate();
            ui.add_space(4.0);
            egui::Grid::new("chinfo").num_columns(2).spacing([8.0, 2.0]).show(ui, |ui| {
                ui.weak(tr!("Einheit", "Unit"));
                ui.label(if ch.unit.is_empty() {
                    "–".to_string()
                } else {
                    format!("{} ({})", ch.unit, q.name())
                });
                ui.end_row();
                ui.weak(tr!("Abtastrate", "Sample rate"));
                ui.label(fs.map(|f| format!("{} Hz", fmt_num(f))).unwrap_or_else(|| tr!("unbekannt", "unknown").into()));
                ui.end_row();
                ui.weak(tr!("Werte", "Samples"));
                ui.label(ch.len().to_string());
                ui.end_row();
                ui.weak(if ch.x_is_time { tr!("Dauer", "Duration") } else { tr!("x-Spanne", "X range") });
                ui.label(format!("{} {}", fmt_num(ch.duration()), ch.x_unit));
                ui.end_row();
            });
        }
        ui.add_space(4.0);
        ui.checkbox(&mut st.fs_override_on, tr!("Abtastrate überschreiben", "Override sample rate"));
        if st.fs_override_on {
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut st.fs_override).range(0.001..=1e9).speed(10.0));
                ui.label("Hz");
            });
            ui.weak(tr!(
                "Nur nötig, wenn die Datei keine Zeitinformation enthält.",
                "Only needed if the file has no timing information."
            ));
        }
        ui.separator();
        ui.horizontal(|ui| {
            ui.strong(tr!("Auswahl", "Selection"));
            ui.weak(tr!("(Statistik, Matrix)", "(statistics, matrix)"));
        });
        ui.horizontal(|ui| {
            if ui.small_button(tr!("alle", "all")).clicked() {
                st.checked.iter_mut().for_each(|c| *c = true);
            }
            if ui.small_button(tr!("keine", "none")).clicked() {
                st.checked.iter_mut().for_each(|c| *c = false);
            }
        });
        egui::ScrollArea::vertical().id_salt("chlist").show(ui, |ui| {
            for (i, n) in names.iter().enumerate() {
                if let Some(c) = st.checked.get_mut(i) {
                    ui.checkbox(c, n);
                }
            }
        });
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.ctx = ui.ctx().clone();
        self.handle_finished();

        let dropped: Vec<PathBuf> = ui.ctx().input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        for p in dropped {
            self.load_path(p);
        }

        egui::Panel::top("toolbar").show(ui, |ui| {
            ui.add_space(3.0);
            self.toolbar(ui);
            ui.add_space(2.0);
        });
        egui::Panel::bottom("status").show(ui, |ui| self.status_bar(ui));
        egui::Panel::left("side").resizable(true).default_size(270.0).show(ui, |ui| {
            egui::ScrollArea::vertical().id_salt("side-scroll").show(ui, |ui| self.side_panel(ui));
        });
        egui::CentralPanel::default().show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for t in Tab::ALL {
                    ui.selectable_value(&mut self.state.tab, t, RichText::new(t.name()).size(15.0));
                }
            });
            ui.separator();
            tabs::show(ui, self);
        });

        // Hinweis beim Ziehen von Dateien über das Fenster
        if ui.ctx().input(|i| !i.raw.hovered_files.is_empty()) {
            let screen = ui.ctx().content_rect();
            let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("drop")));
            painter.rect_filled(screen, 0.0, egui::Color32::from_black_alpha(150));
            painter.text(
                screen.center(),
                egui::Align2::CENTER_CENTER,
                tr!("Datei loslassen zum Laden", "Drop file to load it"),
                egui::FontId::proportional(28.0),
                egui::Color32::WHITE,
            );
        }

        // Nur mit SUITE_SCREENSHOTS: automatische Bildschirmfotos für die Doku
        let ctx = ui.ctx().clone();
        super::showcase::tick(self, &ctx);
    }
}
