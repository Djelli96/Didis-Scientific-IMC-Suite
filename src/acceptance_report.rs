//! A single acceptance result feeds the machine-readable and PDF reports.

use std::{fs::OpenOptions, io::Write, path::Path};

use anyhow::{Context, Result};
use serde::Serialize;

use crate::{
    acceptance::{Polarity, TestReport, Verdict},
    report::{
        self, AnalysisOutput, Table, Value,
        document::{ReportData, ReportMeta, ReportOptions},
    },
};

/// Identifies a completed STUDIO handoff and the exact submitted recording.
#[derive(Debug, Serialize)]
pub struct RunIdentity {
    pub id: String,
    pub recording_sha256: String,
}

pub fn write_json(result: &TestReport, path: &Path) -> Result<()> {
    write_new(path, &json_bytes(result, None)?)
}

pub fn write_pdf(result: &TestReport, path: &Path) -> Result<()> {
    write_new(path, &pdf_bytes(result, None)?)
}

pub fn write_run_json(result: &TestReport, run: &RunIdentity, path: &Path) -> Result<()> {
    write_new(path, &json_bytes(result, Some(run))?)
}

pub fn write_run_pdf(result: &TestReport, run: &RunIdentity, path: &Path) -> Result<()> {
    write_new(path, &pdf_bytes(result, Some(run))?)
}

fn json_bytes(result: &TestReport, run: Option<&RunIdentity>) -> Result<Vec<u8>> {
    #[derive(Serialize)]
    struct Document<'a> {
        #[serde(flatten)]
        report: &'a TestReport,
        #[serde(skip_serializing_if = "Option::is_none")]
        run: Option<&'a RunIdentity>,
    }

    let mut bytes = serde_json::to_vec_pretty(&Document { report: result, run })?;
    bytes.push(b'\n');
    Ok(bytes)
}

fn pdf_bytes(result: &TestReport, run: Option<&RunIdentity>) -> Result<Vec<u8>> {
    let report = document(result, run);
    let composed = report::document::compose(&report)?;
    report::pdf::render(&report, &composed)
}

fn write_new(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path).with_context(|| {
        tr_fmt!(
            "Bericht '{}' kann nicht neu angelegt werden",
            "Could not create new report '{}'",
            path.display()
        )
    })?;
    file.write_all(bytes)
        .and_then(|()| file.sync_all())
        .with_context(|| tr_fmt!("Bericht '{}' konnte nicht geschrieben werden", "Could not write report '{}'", path.display()))
}

pub fn verdict_label(verdict: Verdict) -> &'static str {
    match verdict {
        Verdict::Pass => tr!("Bestanden", "Passed"),
        Verdict::Fail => tr!("Nicht bestanden", "Failed"),
        Verdict::Inconclusive => tr!("Nicht entscheidbar", "Inconclusive"),
    }
}

pub fn metric_label(metric: &str) -> &str {
    match metric {
        "peak_excursion" => tr!("Spitzenauslenkung", "Peak excursion"),
        "pulse_width" => tr!("Pulsbreite", "Pulse width"),
        "absolute_charge" => tr!("Ladungsbetrag", "Absolute charge"),
        "i2t" => "I²t",
        "minimum_voltage" => tr!("Minimale Spannung", "Minimum voltage"),
        _ => metric,
    }
}

fn display_number(value: Option<f64>) -> Value {
    // Preserve the comparison precision rather than rounding close to a limit.
    value.map_or_else(|| "–".into(), |value| value.to_string().into())
}

fn document(result: &TestReport, run: Option<&RunIdentity>) -> ReportData {
    let mut details = Table::key_values(
        tr!("Prüflauf", "Acceptance run"),
        vec![
            (tr!("Aufnahme", "Recording"), result.source.display().to_string().into(), ""),
            (tr!("Profil", "Profile"), result.profile.name.clone().into(), ""),
            (tr!("Profilrevision", "Profile revision"), result.profile.revision.clone().into(), ""),
            (tr!("Suite-Version", "Suite version"), result.suite_version.clone().into(), ""),
            (tr!("Ergebnis", "Verdict"), verdict_label(result.verdict).into(), ""),
        ],
    );
    if let Some(run) = run {
        details.push(vec![tr!("Prüflauf-ID", "Run ID").into(), run.id.clone().into(), "".into()]);
        details.push(vec!["SHA-256".into(), run.recording_sha256.clone().into(), "".into()]);
    }
    details.note = result.reason.clone();

    let mut sections = Vec::new();
    for (settings, channel) in result.profile.channels.iter().zip(&result.channels) {
        let mut section = AnalysisOutput::new(tr!("Kanäle", "Channels"), &channel.name, &channel.name);
        section.summary.push(tr_fmt!(
            "{} · Einheit erwartet: {} · vorgefunden: {}",
            "{} · Unit expected: {} · found: {}",
            verdict_label(channel.verdict),
            channel.expected_unit,
            channel.unit.as_deref().unwrap_or("–")
        ));
        if let Some(reason) = &channel.reason {
            section.summary.push(reason.clone());
        }
        let polarity = match settings.polarity {
            Polarity::Absolute => tr!("Betrag", "Absolute"),
            Polarity::Positive => tr!("Positiv", "Positive"),
            Polarity::Negative => tr!("Negativ", "Negative"),
        };
        let window = settings.time_window_s.map_or_else(
            || tr!("gesamte Aufnahme", "entire recording").into(),
            |[start, end]| format!("{start} … {end} s"),
        );
        section.summary.push(tr_fmt!(
            "Zeitfenster: {window} · Polarität: {polarity} · Grundwert: {} · Breitenpegel: {}",
            "Time window: {window} · polarity: {polarity} · baseline: {} · width fraction: {}",
            settings.baseline,
            settings.width_fraction
        ));

        let mut table = Table::new(
            tr!("Grenzwerte", "Limits"),
            &[
                tr!("Kennwert", "Metric"),
                tr!("Messwert", "Measured"),
                tr!("Einheit", "Unit"),
                "Min",
                "Max",
                tr!("Ergebnis", "Verdict"),
            ],
        );
        for check in &channel.checks {
            table.push(vec![
                metric_label(check.metric).into(),
                display_number(check.measured),
                check.unit.clone().into(),
                display_number(check.minimum),
                display_number(check.maximum),
                verdict_label(check.verdict).into(),
            ]);
        }
        section.tables.push(table);
        if let Some(observation) = &channel.measured {
            let unit = channel.unit.as_deref().unwrap_or("");
            let mut observed = Table::key_values(
                tr!("Beobachtete Werte", "Observed values"),
                vec![
                    (tr!("Spitzenwert mit Vorzeichen", "Signed peak"), display_number(observation.signed_peak), unit),
                    (tr!("Zeitpunkt der Spitze", "Peak time"), display_number(observation.time_s), "s"),
                    (tr!("Pulsbreite", "Pulse width"), display_number(observation.width_s), "s"),
                    (tr!("Ladung", "Charge"), display_number(observation.charge_c), "C"),
                    ("I²t", display_number(observation.i2t_a2s), "A²s"),
                    (tr!("Minimale Spannung", "Minimum voltage"), display_number(observation.voltage_min_v), "V"),
                ],
            );
            if let Some(index) = observation.sample_index {
                observed.push(vec![tr!("Sample-Index", "Sample index").into(), index.to_string().into(), "".into()]);
            }
            section.tables.push(observed);
        }
        sections.push(section);
    }

    if !result.import_warnings.is_empty() || !result.import_notes.is_empty() {
        let mut diagnostics = AnalysisOutput::new(tr!("Datenqualität", "Data quality"), tr!("Importdiagnose", "Import diagnostics"), "");
        diagnostics
            .summary
            .extend(result.import_warnings.iter().map(|message| tr_fmt!("Warnung: {message}", "Warning: {message}")));
        diagnostics
            .summary
            .extend(result.import_notes.iter().filter(|message| !result.import_warnings.contains(message)).cloned());
        sections.push(diagnostics);
    }

    ReportData {
        meta: ReportMeta {
            title: tr!("Prüfbericht", "Acceptance report").into(),
            subtitle: verdict_label(result.verdict).into(),
            project: result.profile.name.clone(),
            ..Default::default()
        },
        sources: vec![details],
        sections,
        options: ReportOptions {
            include_plots: false,
            ..Default::default()
        },
    }
}
