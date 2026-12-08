use std::path::PathBuf;

use eframe::egui;

use crate::studio::{StudioAction, StudioLaunch};

#[derive(Default)]
pub(super) struct StudioDialog {
    pub open: bool,
    executable: Option<PathBuf>,
    experiment: Option<PathBuf>,
    from_database: bool,
    database_link: String,
    action: StudioAction,
    pending_start: Option<PendingStart>,
    outcome: Option<Result<u32, String>>,
}

struct PendingStart {
    launch: StudioLaunch,
    action: StudioAction,
}

impl StudioDialog {
    pub fn show(&mut self, ctx: &egui::Context) {
        if !self.open {
            self.pending_start = None;
            return;
        }
        let mut open = self.open;
        egui::Window::new(tr!("imc STUDIO · Experiment starten", "imc STUDIO · Launch experiment"))
            .id(egui::Id::unique("studio-experiment-launch"))
            .open(&mut open)
            .default_width(465.0)
            .collapsible(false)
            .show(ctx, |ui| self.contents(ui));
        self.open = open;
        if self.open {
            self.confirm_start(ctx);
        } else {
            self.pending_start = None;
        }
    }

    fn contents(&mut self, ui: &mut egui::Ui) {
        ui.label(tr!(
            "Öffnet eine neue STUDIO-Instanz. Kein Zugriff auf laufende Messungen.",
            "Opens a new STUDIO instance. Does not connect to running measurements."
        ));
        let executable_changed = choose_path(ui, tr!("STUDIO wählen …", "Choose STUDIO …"), "exe", &mut self.executable);
        let previous_source = self.from_database;
        ui.horizontal(|ui| {
            ui.radio_value(&mut self.from_database, false, tr!("Lokale Datei", "Local file"));
            ui.radio_value(&mut self.from_database, true, tr!("STUDIO-Datenbank", "STUDIO database"));
        });
        let experiment_changed = if self.from_database {
            let label = ui.label(tr!("Datenbankverweis des Experiments", "Experiment database reference"));
            ui.add(
                egui::TextEdit::singleline(&mut self.database_link)
                    .hint_text(r"imcDB://DB\StandardProject\MyExperiment")
                    .desired_width(420.0),
            )
            .labelled_by(label.id)
            .changed()
        } else {
            choose_path(ui, tr!("Experiment wählen …", "Choose experiment …"), "imcstudio", &mut self.experiment)
        };
        let previous_action = self.action;
        egui::ComboBox::from_id_salt("studio-launch-action")
            .selected_text(action_label(self.action))
            .show_ui(ui, |ui| {
                for action in [StudioAction::Open, StudioAction::Measure, StudioAction::Sequence] {
                    ui.selectable_value(&mut self.action, action, action_label(action));
                }
            });
        if executable_changed || experiment_changed || self.from_database != previous_source || self.action != previous_action {
            self.outcome = None;
        }

        let target_available = if self.from_database {
            !self.database_link.trim().is_empty()
        } else {
            self.experiment.is_some()
        };
        if ui
            .add_enabled(
                self.executable.is_some() && target_available,
                egui::Button::new(tr!("STUDIO starten", "Launch STUDIO")),
            )
            .clicked()
            && let Some(executable) = self.executable.as_deref()
        {
            self.outcome = None;
            let launch = match (self.from_database, self.experiment.as_deref()) {
                (true, _) => StudioLaunch::from_database(executable, &self.database_link, self.action),
                (false, Some(experiment)) => StudioLaunch::new(executable, experiment, self.action),
                (false, None) => return,
            };
            match launch {
                Ok(launch) if self.action == StudioAction::Open => {
                    self.launch(launch);
                }
                Ok(launch) => {
                    self.pending_start = Some(PendingStart { launch, action: self.action });
                }
                Err(error) => self.outcome = Some(Err(format!("{error:#}"))),
            }
        }
        match &self.outcome {
            Some(Ok(pid)) => {
                ui.label(tr_fmt!("STUDIO-Prozess gestartet (PID {pid}).", "STUDIO process started (PID {pid})."));
            }
            Some(Err(error)) => {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            None => {}
        }
    }

    fn confirm_start(&mut self, ctx: &egui::Context) {
        let Some(pending) = &self.pending_start else { return };
        let response = egui::Modal::new(egui::Id::unique("studio-confirm-active-start")).show(ctx, |ui| {
            ui.set_max_width(440.0);
            ui.heading(tr!("Start bestätigen", "Confirm start"));
            ui.label(pending.launch.experiment_argument().to_string_lossy());
            ui.label(tr!(
                "Diese Aktion kann eine echte Messung oder einen Prüfablauf am angeschlossenen Gerät starten.",
                "This action can start a real measurement or test sequence on the connected device."
            ));
            ui.horizontal(|ui| {
                if ui.button(tr!("Abbrechen", "Cancel")).clicked() {
                    ui.close();
                }
                ui.button(action_label(pending.action)).clicked()
            })
            .inner
        });
        if response.should_close() {
            self.pending_start = None;
        } else if response.inner
            && let Some(pending) = self.pending_start.take()
        {
            self.launch(pending.launch);
        }
    }

    fn launch(&mut self, launch: StudioLaunch) {
        self.outcome = Some(launch.spawn().map_err(|error| format!("{error:#}")));
    }
}

fn choose_path(ui: &mut egui::Ui, title: &str, extension: &str, selection: &mut Option<PathBuf>) -> bool {
    ui.horizontal(|ui| {
        let mut changed = false;
        if ui.button(title).clicked()
            && let Some(path) = rfd::FileDialog::new().set_title(title).add_filter("imc STUDIO", &[extension]).pick_file()
        {
            *selection = Some(path);
            changed = true;
        }
        if let Some(path) = selection {
            let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy();
            ui.add(egui::Label::new(name.as_ref()).truncate()).on_hover_text(path.display().to_string());
        }
        changed
    })
    .inner
}

fn action_label(action: StudioAction) -> &'static str {
    match action {
        StudioAction::Open => tr!("Nur Experiment öffnen", "Open experiment only"),
        StudioAction::Measure => tr!("Messung starten", "Start measurement"),
        StudioAction::Sequence => tr!("Sequencer starten", "Start sequencer"),
    }
}
