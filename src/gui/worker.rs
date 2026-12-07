//! Hintergrund-Threads: Import, Analysen und Exporte blockieren die Oberfläche nicht.

use std::panic::AssertUnwindSafe;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Instant;

use anyhow::anyhow;
use eframe::egui;

use super::state::LoadedData;
use crate::data::Channel;
use crate::report::AnalysisOutput;

pub enum Output {
    Results(Vec<AnalysisOutput>),
    Loaded(Box<LoadedData>),
    /// Neuer Kanal für die Datenversion, aus der er berechnet wurde.
    NewChannel {
        revision: Arc<()>,
        channel: Channel,
        result: Option<AnalysisOutput>,
    },
    Exported(PathBuf),
}

pub struct Finished {
    pub title: String,
    pub result: anyhow::Result<Output>,
    pub seconds: f64,
}

pub struct Worker {
    tx: Sender<Finished>,
    rx: Receiver<Finished>,
    pub running: Vec<String>,
}

impl Default for Worker {
    fn default() -> Self {
        let (tx, rx) = channel();
        Self { tx, rx, running: vec![] }
    }
}

impl Worker {
    pub fn spawn(&mut self, ctx: &egui::Context, title: impl Into<String>, job: impl FnOnce() -> anyhow::Result<Output> + Send + 'static) {
        let title = title.into();
        self.running.push(title.clone());
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let t = Instant::now();
            let result = std::panic::catch_unwind(AssertUnwindSafe(job)).unwrap_or_else(|p| {
                let msg = p
                    .downcast_ref::<String>()
                    .cloned()
                    .or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()))
                    .unwrap_or_default();
                Err(anyhow!("Interner Fehler: {msg}"))
            });
            let _ = tx.send(Finished {
                title,
                result,
                seconds: t.elapsed().as_secs_f64(),
            });
            ctx.request_repaint();
        });
    }

    pub fn poll(&mut self) -> Vec<Finished> {
        let done: Vec<Finished> = self.rx.try_iter().collect();
        for f in &done {
            if let Some(i) = self.running.iter().position(|t| *t == f.title) {
                self.running.remove(i);
            }
        }
        done
    }

    pub fn busy(&self) -> bool {
        !self.running.is_empty()
    }
}
