//! Messunsicherheit nach GUM (JCGM 100:2008).

use anyhow::{Result, ensure};

use crate::dsp::special::{norm_ppf, t_ppf};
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

/// Use Student-t coverage at 95 % unless a valid manual factor is supplied.
pub fn gum(sig: &Signal, type_b: &[TypeB], coverage_factor: Option<f64>) -> Result<AnalysisOutput> {
    ensure!(
        type_b.iter().all(|source| source.half_width.is_finite() && source.half_width >= 0.0),
        tr!(
            "Typ-B-Unsicherheiten müssen endlich und nichtnegativ sein",
            "Type B uncertainties must be finite and nonnegative"
        )
    );
    ensure!(
        coverage_factor.is_none_or(|k| k.is_finite() && k > 0.0),
        tr!(
            "Der Erweiterungsfaktor muss endlich und positiv sein",
            "Coverage factor must be finite and positive"
        )
    );
    let x = &sig.values;
    ensure!(
        !x.is_empty() && x.iter().all(|value| value.is_finite()),
        tr!(
            "Die Unsicherheitsrechnung benötigt endliche Messwerte",
            "Uncertainty evaluation requires finite samples"
        )
    );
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
    let uc = comps.iter().map(|part| part.3).fold(0.0_f64, f64::hypot);
    // Type B degrees of freedom are assumed infinite in the absence of
    // calibration degrees of freedom supplied by the user.
    let nu_eff = if u_a > 0.0 { (n - 1.0) / (u_a / uc).powi(4) } else { f64::INFINITY };
    let k95 = if nu_eff <= 1e8 { t_ppf(0.975, nu_eff) } else { norm_ppf(0.975) };
    let coverage_factor = coverage_factor.unwrap_or(k95);
    for (name, typ, dist, ui) in &comps {
        budget.push(vec![
            Value::Text(name.clone()),
            Value::Text(typ.to_string()),
            Value::Text(dist.clone()),
            Value::Num(*ui),
            Value::Num(if uc > 0.0 { 100.0 * (ui / uc).powi(2) } else { 0.0 }),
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
            (tr!("Effektive Freiheitsgrade ν_eff", "Effective degrees of freedom ν_eff"), nu_eff.into(), ""),
            (tr!("Erweiterungsfaktor für 95 %", "Coverage factor for 95%"), k95.into(), ""),
            (tr!("Erweiterungsfaktor k", "Coverage factor k"), coverage_factor.into(), ""),
            (tr!("Erweiterte Unsicherheit U", "Expanded uncertainty U"), big_u.into(), u),
            (tr!("Vertrauensbereich unten", "Lower confidence limit"), (mean - big_u).into(), u),
            (tr!("Vertrauensbereich oben", "Upper confidence limit"), (mean + big_u).into(), u),
        ],
    ));
    out.summary.push(
        tr!(
            "Welch-Satterthwaite: Typ-B-Beiträge ohne angegebene Freiheitsgrade werden mit ν = ∞ angesetzt.",
            "Welch–Satterthwaite: Type B contributions without supplied degrees of freedom use ν = ∞."
        )
        .into(),
    );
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
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signal() -> Signal {
        Signal {
            name: "Repeatability".into(),
            unit: "V".into(),
            values: vec![1.0, 3.0],
            fs: 100.0,
            t0: 0.0,
            processing: None,
        }
    }

    #[test]
    fn gum_rejects_negative_type_b_uncertainties() {
        let invalid = TypeB {
            name: "Calibration".into(),
            half_width: -1.0,
            distribution: Distribution::Rectangular,
        };
        assert!(gum(&signal(), &[invalid], None).is_err());
    }

    #[test]
    fn gum_uses_welch_satterthwaite_and_students_t_for_95_percent() {
        let part = TypeB {
            name: "Calibration".into(),
            half_width: 3.0_f64.sqrt(),
            distribution: Distribution::Rectangular,
        };
        let report = gum(&signal(), std::slice::from_ref(&part), None).unwrap();
        let metrics = &report.tables[1].rows;
        let Value::Num(nu_eff) = metrics[4][1] else {
            panic!("Expected degrees of freedom")
        };
        assert!((nu_eff - 4.0).abs() < 1e-12);
        let Value::Num(k) = metrics[6][1] else { panic!("Expected a coverage factor") };
        assert!((k - 2.776_445).abs() < 1e-5);
        assert_eq!(gum(&signal(), &[part], Some(3.0)).unwrap().tables[1].rows[6][1], Value::Num(3.0));
    }
}
