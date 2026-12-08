//! Hintergrund-Threads: Import, Analysen und Exporte blockieren die Oberfläche nicht.

use std::panic::AssertUnwindSafe;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Instant;

use anyhow::anyhow;
use eframe::egui;

use super::state::LoadedData;
use crate::acceptance::TestReport;
use crate::data::{Channel, Dataset, TableConfig};
use crate::locale::Language;
use crate::report::AnalysisOutput;

pub enum Output {
    Results {
        revision: Arc<()>,
        items: Vec<AnalysisOutput>,
    },
    Loaded(Box<LoadedData>),
    TableConverted {
        revision: Arc<()>,
        config: TableConfig,
        dataset: Box<Dataset>,
    },
    Imc3Preview(PathBuf, Vec<crate::io::imc3::ChannelPreview>),
    /// Neuer Kanal für die Datenversion, aus der er berechnet wurde.
    NewChannel {
        revision: Arc<()>,
        channel: Box<Channel>,
        result: Option<AnalysisOutput>,
    },
    Exported(PathBuf),
    ReportPreview(String),
    TestEvaluated(Arc<TestReport>),
}

pub struct Finished {
    pub job_id: u64,
    pub title: String,
    pub result: anyhow::Result<Output>,
    pub seconds: f64,
}

pub struct Worker {
    tx: Sender<Finished>,
    rx: Receiver<Finished>,
    pub running: Vec<String>,
    next_job_id: u64,
}

impl Default for Worker {
    fn default() -> Self {
        let (tx, rx) = channel();
        Self {
            tx,
            rx,
            running: vec![],
            next_job_id: 0,
        }
    }
}

impl Worker {
    pub fn spawn(&mut self, ctx: &egui::Context, title: impl Into<String>, job: impl FnOnce() -> anyhow::Result<Output> + Send + 'static) -> u64 {
        let job_id = self.next_job_id;
        self.next_job_id = self.next_job_id.wrapping_add(1);
        let title = title.into();
        self.running.push(title.clone());
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        let language = Language::current();
        std::thread::spawn(move || {
            language.set();
            let t = Instant::now();
            let result = std::panic::catch_unwind(AssertUnwindSafe(job)).unwrap_or_else(|p| {
                let msg = p
                    .downcast_ref::<String>()
                    .cloned()
                    .or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()))
                    .unwrap_or_default();
                Err(anyhow!(tr_fmt!("Interner Fehler: {msg}", "Internal error: {msg}")))
            });
            let _ = tx.send(Finished {
                job_id,
                title,
                result,
                seconds: t.elapsed().as_secs_f64(),
            });
            ctx.request_repaint();
        });
        job_id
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn pending_jobs_keep_the_language_chosen_when_started() {
        std::thread::spawn(|| {
            Language::English.set();
            let mut worker = Worker::default();
            let ctx = egui::Context::default();
            let (resume, wait) = channel();
            worker.spawn(&ctx, "test", move || {
                wait.recv()?;
                anyhow::bail!(tr!("Deutsche Meldung", "English message"));
            });
            Language::German.set();
            resume.send(()).unwrap();
            let finished = worker.rx.recv_timeout(Duration::from_secs(5)).unwrap();
            assert!(matches!(finished.result, Err(error) if error.to_string() == "English message"));
            assert_eq!(Language::current(), Language::German);
        })
        .join()
        .unwrap();
    }
}
