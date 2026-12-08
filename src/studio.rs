//! Documented imc STUDIO experiment launch. This module does not connect to a
//! running experiment or a measurement device.

use std::{
    ffi::OsStr,
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context, Result, ensure};

const DATABASE_PREFIX: &str = "imcDB://";

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum StudioAction {
    #[default]
    Open,
    Measure,
    Sequence,
}

impl StudioAction {
    fn argument(self) -> Option<&'static str> {
        match self {
            Self::Open => None,
            Self::Measure => Some("/do[StartMeasurement]"),
            Self::Sequence => Some("/do[StartSequencer]"),
        }
    }
}

pub struct StudioLaunch {
    executable: PathBuf,
    experiment: Experiment,
    action: StudioAction,
}

enum Experiment {
    File(PathBuf),
    Database(String),
}

impl StudioLaunch {
    /// Validate argument shape without requiring STUDIO or a test device.
    pub fn new(executable: &Path, experiment: &Path, action: StudioAction) -> Result<Self> {
        ensure!(
            has_extension(experiment, "imcstudio"),
            tr!(
                "Experiment muss eine lokale .imcstudio-Datei sein",
                "Experiment must be a local .imcstudio file"
            )
        );
        Self::with_experiment(executable, Experiment::File(std::path::absolute(experiment)?), action)
    }

    /// Accept a native file path or a documented STUDIO database reference.
    pub fn from_argument(executable: &Path, experiment: &OsStr, action: StudioAction) -> Result<Self> {
        if let Some(link) = experiment.to_str().filter(|text| text.starts_with(DATABASE_PREFIX)) {
            return Self::from_database(executable, link, action);
        }
        Self::new(executable, Path::new(experiment), action)
    }

    /// STUDIO, not the Suite, resolves or opens the selected database.
    pub fn from_database(executable: &Path, link: &str, action: StudioAction) -> Result<Self> {
        let valid = link.strip_prefix(DATABASE_PREFIX).is_some_and(|target| {
            let mut parts = target.split('\\');
            (0..3).all(|_| {
                parts.next().is_some_and(|part| {
                    !part.trim().is_empty() && !matches!(part, "." | "..") && !part.contains(['/', '"']) && !part.chars().any(char::is_control)
                })
            }) && parts.next().is_none()
        });
        ensure!(
            valid,
            tr!(
                r"Datenbankverweis im Format imcDB://Datenbank\Projekt\Experiment erwartet",
                r"Expected a database reference in the form imcDB://Database\Project\Experiment"
            )
        );
        Self::with_experiment(executable, Experiment::Database(link.into()), action)
    }

    fn with_experiment(executable: &Path, experiment: Experiment, action: StudioAction) -> Result<Self> {
        ensure!(
            has_extension(executable, "exe"),
            tr!("STUDIO-Pfad muss auf eine Windows-.exe verweisen", "STUDIO path must point to a Windows .exe")
        );
        Ok(Self {
            executable: std::path::absolute(executable)?,
            experiment,
            action,
        })
    }

    pub fn executable(&self) -> &Path {
        &self.executable
    }

    pub fn arguments(&self) -> impl Iterator<Item = &OsStr> {
        std::iter::once(self.experiment_argument()).chain(self.action.argument().map(OsStr::new))
    }

    pub fn experiment_argument(&self) -> &OsStr {
        match &self.experiment {
            Experiment::File(path) => path.as_os_str(),
            Experiment::Database(link) => OsStr::new(link),
        }
    }

    /// Returns only the new process ID, not confirmation of a running test.
    pub fn spawn(&self) -> Result<u32> {
        ensure!(
            cfg!(windows),
            tr!("Zum Starten von imc STUDIO ist Windows erforderlich", "Launching imc STUDIO requires Windows")
        );
        ensure!(
            self.executable.is_file(),
            tr_fmt!(
                "STUDIO-Programmdatei nicht gefunden: {}",
                "STUDIO executable not found: {}",
                self.executable.display()
            )
        );
        if let Experiment::File(experiment) = &self.experiment {
            ensure!(
                experiment.is_file(),
                tr_fmt!("Experimentdatei nicht gefunden: {}", "Experiment file not found: {}", experiment.display())
            );
        }
        let child = Command::new(&self.executable)
            .args(self.arguments())
            .spawn()
            .with_context(|| tr_fmt!("{} konnte nicht gestartet werden", "Could not start {}", self.executable.display()))?;
        Ok(child.id())
    }
}

fn has_extension(path: &Path, extension: &str) -> bool {
    path.extension().and_then(OsStr::to_str).is_some_and(|ext| ext.eq_ignore_ascii_case(extension))
}
