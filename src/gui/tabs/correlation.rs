//! Register „Korrelation“: Korrelationsmatrix der ausgewählten Kanäle,
//! Kreuzkorrelation Haupt ↔ Zweitkanal (Zeitversatz) und Standardpaare.

use eframe::egui;

use super::{combo, log_err, run_tip, section};
use crate::analysis::correlation::{self, Method};
use crate::gui::app::App;

pub fn params(ui: &mut egui::Ui, app: &mut App) {
    ui.horizontal_wrapped(|ui| {
        section(ui, "Matrix");
        combo(ui, "corr-method", "Verfahren", &mut app.state.p.corr_method, &Method::ALL, Method::name);
        if run_tip(
            ui,
            "Korrelationsmatrix der Auswahl",
            "Alle links angehakten Kanäle paarweise; unterschiedliche Abtastraten und Startzeiten werden angeglichen",
        ) {
            matrix_action(app);
        }
    });
    ui.horizontal_wrapped(|ui| {
        section(ui, "Paare");
        if run_tip(
            ui,
            "Kreuzkorrelation Haupt ↔ Zweit",
            "Ähnlichkeit in Abhängigkeit vom Zeitversatz – liefert Zeitversatz zwischen zwei Kanälen und die Phasenverschiebung bei der dominanten Frequenz",
        ) {
            cross_action(app);
        }
        if run_tip(
            ui,
            "Standardpaare xl/xr, yl/yr, zl/zr",
            "Kreuzkorrelation für links/rechts-Sensorpaare, sofern die Kanäle so heißen",
        ) && let Some(ds) = app.state.dataset()
        {
            app.analyze("Standardpaare", move || {
                let (mut outs, problems) = correlation::standard_pairs(&ds, &[("xl", "xr"), ("yl", "yr"), ("zl", "zr")]);
                if outs.is_empty() {
                    anyhow::bail!("Keine Standardpaare auswertbar: {}", problems.join("; "));
                }
                if !problems.is_empty() {
                    outs[0].summary.push(format!("Nicht ausgewertet: {}", problems.join("; ")));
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
    ui.weak(format!(
        "Matrix: {} · Paar: {} ↔ {}",
        if sel.len() >= 2 {
            sel.join(", ")
        } else {
            "bitte links mindestens zwei Kanäle anhaken".into()
        },
        pair.0.map(String::as_str).unwrap_or("–"),
        pair.1.map(String::as_str).unwrap_or("–")
    ));
}

fn matrix_action(app: &mut App) {
    let Some(ds) = app.state.dataset() else { return };
    let idx = app.state.checked_indices();
    if idx.len() < 2 {
        log_err(app, anyhow::anyhow!("Für die Matrix links mindestens zwei Kanäle anhaken"));
        return;
    }
    let names: Vec<String> = idx.iter().filter_map(|&i| ds.channels.get(i).map(|c| c.name.clone())).collect();
    let m = app.state.p.corr_method;
    app.analyze("Korrelationsmatrix", move || Ok(vec![correlation::matrix(&ds, &names, m)]));
}

fn cross_action(app: &mut App) {
    let Some(ds) = app.state.dataset() else { return };
    let (a, b) = (app.state.primary, app.state.secondary);
    if a == b {
        log_err(app, anyhow::anyhow!("Bitte links einen anderen Zweitkanal wählen"));
        return;
    }
    let (Some(na), Some(nb)) = (ds.channels.get(a).map(|c| c.name.clone()), ds.channels.get(b).map(|c| c.name.clone())) else {
        return;
    };
    app.analyze("Kreuzkorrelation", move || Ok(vec![correlation::cross(&ds, &na, &nb)?]));
}
