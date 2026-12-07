//! Messunsicherheit nach GUM (JCGM 100:2008).

use crate::report::{AnalysisOutput, Table, Value, fmt_num};

use super::Signal;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Distribution {
    Rectangular,
    Triangular,
    Normal,
}

impl Distribution {
    pub const ALL: [Distribution; 3] = [Distribution::Rectangular, Distribution::Triangular, Distribution::Normal];

    pub fn divisor(self) -> f64 {
        match self {
            Distribution::Rectangular => 3f64.sqrt(),
            Distribution::Triangular => 6f64.sqrt(),
            Distribution::Normal => 2.0,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Distribution::Rectangular => tr!("Rechteck", "Rectangular"),
            Distribution::Triangular => tr!("Dreieck", "Triangular"),
            Distribution::Normal => "Normal (k = 2)",
        }
    }
}

#[derive(Clone, Debug)]
pub struct TypeB {
    pub name: String,
    /// Halbbreite (Rechteck/Dreieck) bzw. erweiterte Unsicherheit (Normal, k = 2)
    pub half_width: f64,
    pub distribution: Distribution,
}

pub fn gum(sig: &Signal, type_b: &[TypeB], coverage_factor: f64) -> AnalysisOutput {
    let x = &sig.values;
    let n = x.len() as f64;
    let mean = x.iter().sum::<f64>() / n;
    let sd = if n > 1.0 {
        (x.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (n - 1.0)).sqrt()
    } else {
        0.0
    };
    let u_a = sd / n.sqrt();
    let u = sig.unit.as_str();
    let mut budget = Table::new(
        tr!("Unsicherheitsbudget", "Uncertainty budget"),
        &[
            tr!("Quelle", "Source"),
            tr!("Typ", "Type"),
            tr!("Verteilung", "Distribution"),
            tr!("Standardunsicherheit u", "Standard uncertainty u"),
            tr!("Anteil an u_c² [%]", "Share of u_c² [%]"),
        ],
    );
    let mut comps = vec![(
        tr!("Wiederholbarkeit (Streuung)", "Repeatability (spread)").to_string(),
        "A",
        "Normal".to_string(),
        u_a,
    )];
    for b in type_b {
        comps.push((b.name.clone(), "B", b.distribution.name().to_string(), b.half_width / b.distribution.divisor()));
    }
    let uc2: f64 = comps.iter().map(|c| c.3 * c.3).sum();
    let uc = uc2.sqrt();
    for (name, typ, dist, ui) in &comps {
        budget.push(vec![
            Value::Text(name.clone()),
            Value::Text(typ.to_string()),
            Value::Text(dist.clone()),
            Value::Num(*ui),
            Value::Num(if uc2 > 0.0 { 100.0 * ui * ui / uc2 } else { 0.0 }),
        ]);
    }
    let big_u = coverage_factor * uc;
    let mut out = AnalysisOutput::new(
        tr!("Messunsicherheit", "Measurement uncertainty"),
        tr!("Messunsicherheit nach GUM", "Measurement uncertainty according to the GUM"),
        sig.label(),
    );
    out.tables
        .push(budget.with_note(tr_fmt!("Einheit der Unsicherheiten: {u}", "Uncertainty unit: {u}")));
    out.tables.push(Table::key_values(
        tr!("Ergebnis", "Result"),
        vec![
            (tr!("Mittelwert", "Mean"), mean.into(), u),
            (tr!("Standardabweichung (Einzelwert)", "Standard deviation (single measurement)"), sd.into(), u),
            (tr!("Anzahl Werte", "Sample count"), (x.len()).into(), ""),
            (tr!("Kombinierte Standardunsicherheit u_c", "Combined standard uncertainty u_c"), uc.into(), u),
            (tr!("Erweiterungsfaktor k", "Coverage factor k"), coverage_factor.into(), ""),
            (tr!("Erweiterte Unsicherheit U", "Expanded uncertainty U"), big_u.into(), u),
            (tr!("Vertrauensbereich unten", "Lower confidence limit"), (mean - big_u).into(), u),
            (tr!("Vertrauensbereich oben", "Upper confidence limit"), (mean + big_u).into(), u),
        ],
    ));
    out.summary.push(tr_fmt!(
        "Messergebnis: ({} ± {}) {u}, k = {}",
        "Measurement result: ({} ± {}) {u}, k = {}",
        fmt_num(mean),
        fmt_num(big_u),
        fmt_num(coverage_factor)
    ));
    if x.len() > 1000 {
        out.summary.push(
            tr!("Hinweis: Bei sehr vielen autokorrelierten Abtastwerten unterschätzt σ/√n die Typ-A-Unsicherheit. \
             Für Wiederholmessungen besser Mittelwerte mehrerer unabhängiger Messungen verwenden.", "Note: When many samples are autocorrelated, σ/√n underestimates Type A uncertainty. For repeat measurements, prefer the means from several independent measurements.")
                .into(),
        );
    }
    out
}
