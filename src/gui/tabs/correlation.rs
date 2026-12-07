//! Register „Korrelation“: Korrelationsmatrix der ausgewählten Kanäle,
//! Kreuzkorrelation Haupt ↔ Zweitkanal (Zeitversatz) und Standardpaare.

use eframe::egui;

use super::{combo, log_err, run_tip, section};
use crate::analysis::correlation::{self, Method};
use crate::gui::app::App;

pub fn params(ui: &mut egui::Ui, app: &mut App) {
    ui.horizontal_wrapped(|ui| {
        section(ui, "Matrix");
        combo(
            ui,
            "corr-method",
            tr!("Verfahren", "Method"),
            &mut app.state.p.corr_method,
            &Method::ALL,
            Method::name,
        );
        if run_tip(
            ui,
            tr!("Korrelationsmatrix der Auswahl", "Correlation matrix for selected channels"),
            tr!(
                "Alle links angehakten Kanäle paarweise; unterschiedliche Abtastraten und Startzeiten werden angeglichen",
                "Compare each pair of channels selected on the left, aligning different sample rates and start times"
            ),
        ) {
            matrix_action(app);
        }
    });
    ui.horizontal_wrapped(|ui| {
        section(ui, tr!("Paare", "Pairs"));
        if run_tip(
            ui,
            tr!("Kreuzkorrelation Haupt ↔ Zweit", "Cross-correlation: primary ↔ secondary"),
            tr!(
                "Ähnlichkeit in Abhängigkeit vom Zeitversatz – liefert Zeitversatz zwischen zwei Kanälen und die Phasenverschiebung bei der dominanten Frequenz",
                "Similarity versus time lag. Estimates the delay between two channels and the phase difference at the dominant frequency.",
            ),
        ) {
            cross_action(app);
        }
        if run_tip(
            ui,
            tr!("Standardpaare xl/xr, yl/yr, zl/zr", "Default pairs xl/xr, yl/yr, zl/zr"),
            tr!("Kreuzkorrelation für links/rechts-Sensorpaare, sofern die Kanäle so heißen", "Cross-correlation for left/right sensor pairs if the channels have these names"),
        ) && let Some(ds) = app.state.dataset()
        {
            app.analyze(tr!("Standardpaare", "Default pairs"), move || {
                let (mut outs, problems) = correlation::standard_pairs(&ds, &[("xl", "xr"), ("yl", "yr"), ("zl", "zr")]);
                if outs.is_empty() {
                    anyhow::bail!("{}", tr_fmt!("Keine Standardpaare auswertbar: {}", "No default pairs could be analyzed: {}", problems.join("; ")));
                }
                if !problems.is_empty() {
                    outs[0].summary.push(tr_fmt!("Nicht ausgewertet: {}", "Not analyzed: {}", problems.join("; ")));
                }
                Ok(outs)
            });
        }
    });
    let names = app.state.channel_names();
    let sel: Vec<&str> = app
        .state
        .checked_indices()
        .into_iter()
        .filter_map(|i| names.get(i).map(String::as_str))
        .collect();
    let pair = (names.get(app.state.primary), names.get(app.state.secondary));
    ui.weak(tr_fmt!(
        "Matrix: {} · Paar: {} ↔ {}",
        "Matrix: {} · Pair: {} ↔ {}",
        if sel.len() >= 2 {
            sel.join(", ")
        } else {
            tr!("bitte links mindestens zwei Kanäle anhaken", "select at least two channels on the left").into()
        },
        pair.0.map(String::as_str).unwrap_or("–"),
        pair.1.map(String::as_str).unwrap_or("–")
    ));
}

fn matrix_action(app: &mut App) {
    let Some(ds) = app.state.dataset() else { return };
    let idx = app.state.checked_indices();
    if idx.len() < 2 {
        log_err(
            app,
            anyhow::anyhow!(tr!(
                "Für die Matrix links mindestens zwei Kanäle anhaken",
                "Select at least two channels on the left to calculate a matrix"
            )),
        );
        return;
    }
    let names: Vec<String> = idx.iter().filter_map(|&i| ds.channels.get(i).map(|c| c.name.clone())).collect();
    let m = app.state.p.corr_method;
    app.analyze(tr!("Korrelationsmatrix", "Correlation matrix"), move || {
        Ok(vec![correlation::matrix(&ds, &names, m)])
    });
}

fn cross_action(app: &mut App) {
    let Some(ds) = app.state.dataset() else { return };
    let (a, b) = (app.state.primary, app.state.secondary);
    if a == b {
        log_err(
            app,
            anyhow::anyhow!(tr!(
                "Bitte links einen anderen Zweitkanal wählen",
                "Select a different secondary channel on the left"
            )),
        );
        return;
    }
    let (Some(na), Some(nb)) = (ds.channels.get(a).map(|c| c.name.clone()), ds.channels.get(b).map(|c| c.name.clone())) else {
        return;
    };
    app.analyze(tr!("Kreuzkorrelation", "Cross-correlation"), move || {
        Ok(vec![correlation::cross(&ds, &na, &nb)?])
    });
}
