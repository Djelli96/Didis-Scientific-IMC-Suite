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
            Distribution::Rectangular => "Rechteck",
            Distribution::Triangular => "Dreieck",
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
        "Unsicherheitsbudget",
        &["Quelle", "Typ", "Verteilung", "Standardunsicherheit u", "Anteil an u_c² [%]"],
    );
    let mut comps = vec![("Wiederholbarkeit (Streuung)".to_string(), "A", "Normal".to_string(), u_a)];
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
    let mut out = AnalysisOutput::new("Messunsicherheit", "Messunsicherheit nach GUM", sig.label());
    out.tables.push(budget.with_note(format!("Einheit der Unsicherheiten: {u}")));
    out.tables.push(Table::key_values(
        "Ergebnis",
        vec![
            ("Mittelwert", mean.into(), u),
            ("Standardabweichung (Einzelwert)", sd.into(), u),
            ("Anzahl Werte", (x.len()).into(), ""),
            ("Kombinierte Standardunsicherheit u_c", uc.into(), u),
            ("Erweiterungsfaktor k", coverage_factor.into(), ""),
            ("Erweiterte Unsicherheit U", big_u.into(), u),
            ("Vertrauensbereich unten", (mean - big_u).into(), u),
            ("Vertrauensbereich oben", (mean + big_u).into(), u),
        ],
    ));
    out.summary.push(format!(
        "Messergebnis: ({} ± {}) {u}, k = {}",
        fmt_num(mean),
        fmt_num(big_u),
        fmt_num(coverage_factor)
    ));
    if x.len() > 1000 {
        out.summary.push(
            "Hinweis: Bei sehr vielen autokorrelierten Abtastwerten unterschätzt σ/√n die Typ-A-Unsicherheit. \
             Für Wiederholmessungen besser Mittelwerte mehrerer unabhängiger Messungen verwenden."
                .into(),
        );
    }
    out
}
