//! Erkennung der physikalischen Größe anhand der Einheit und Umrechnung in SI.
//! Steuert, welche Auswertungen für einen Kanal angeboten werden (z. B. ISO 10816
//! nur für Schwingbeschleunigung/-geschwindigkeit, Leistung nur für U/I).

pub const G0: f64 = 9.80665;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quantity {
    Acceleration,
    Velocity,
    Displacement,
    Voltage,
    Current,
    Power,
    Temperature,
    Force,
    Pressure,
    Strain,
    RotationalSpeed,
    Frequency,
    Unknown,
}

impl Quantity {
    pub fn name(self) -> &'static str {
        match self {
            Quantity::Acceleration => tr!("Beschleunigung", "Acceleration"),
            Quantity::Velocity => tr!("Geschwindigkeit", "Velocity"),
            Quantity::Displacement => tr!("Weg", "Displacement"),
            Quantity::Voltage => tr!("Spannung", "Voltage"),
            Quantity::Current => tr!("Strom", "Current"),
            Quantity::Power => tr!("Leistung", "Power"),
            Quantity::Temperature => tr!("Temperatur", "Temperature"),
            Quantity::Force => tr!("Kraft", "Force"),
            Quantity::Pressure => tr!("Druck", "Pressure"),
            Quantity::Strain => tr!("Dehnung", "Strain"),
            Quantity::RotationalSpeed => tr!("Drehzahl", "Rotational speed"),
            Quantity::Frequency => tr!("Frequenz", "Frequency"),
            Quantity::Unknown => tr!("unbekannt", "unknown"),
        }
    }
}

fn norm(unit: &str) -> String {
    unit.trim()
        .trim_matches(|c| matches!(c, '[' | ']' | '(' | ')'))
        .replace("^2", "²")
        .replace("s2", "s²")
        .replace("**2", "²")
        .replace('μ', "µ")
        .replace(' ', "")
}

/// Faktor in die SI-Basiseinheit der erkannten Größe.
/// Rückgabe `(Größe, Faktor, SI-Einheit)`; z. B. `g → (Beschleunigung, 9.80665, m/s²)`.
pub fn classify(unit: &str) -> (Quantity, f64, &'static str) {
    let u = norm(unit);
    use Quantity::*;

    match u.as_str() {
        "g" | "gn" | "G" => (Acceleration, G0, "m/s²"),
        "m/s²" => (Acceleration, 1.0, "m/s²"),
        "mm/s²" => (Acceleration, 1e-3, "m/s²"),
        "m/s" => (Velocity, 1.0, "m/s"),
        "mm/s" => (Velocity, 1e-3, "m/s"),
        "µm/s" | "um/s" => (Velocity, 1e-6, "m/s"),
        "in/s" | "ips" => (Velocity, 0.0254, "m/s"),
        "m" => (Displacement, 1.0, "m"),
        "mm" => (Displacement, 1e-3, "m"),
        "µm" | "um" => (Displacement, 1e-6, "m"),
        "V" => (Voltage, 1.0, "V"),
        "mV" => (Voltage, 1e-3, "V"),
        "µV" | "uV" => (Voltage, 1e-6, "V"),
        "kV" => (Voltage, 1e3, "V"),
        "A" => (Current, 1.0, "A"),
        "mA" => (Current, 1e-3, "A"),
        "µA" | "uA" => (Current, 1e-6, "A"),
        "kA" => (Current, 1e3, "A"),
        "W" => (Power, 1.0, "W"),
        "kW" => (Power, 1e3, "W"),
        "MW" => (Power, 1e6, "W"),
        "mW" => (Power, 1e-3, "W"),
        "°C" | "degC" | "C°" | "grdC" => (Temperature, 1.0, "°C"),
        "K" => (Temperature, 1.0, "K"),
        "N" => (Force, 1.0, "N"),
        "kN" => (Force, 1e3, "N"),
        "MN" => (Force, 1e6, "N"),
        "Pa" => (Pressure, 1.0, "Pa"),
        "hPa" => (Pressure, 100.0, "Pa"),
        "kPa" => (Pressure, 1e3, "Pa"),
        "MPa" | "N/mm²" => (Pressure, 1e6, "Pa"),
        "bar" => (Pressure, 1e5, "Pa"),
        "mbar" => (Pressure, 100.0, "Pa"),
        "psi" => (Pressure, 6894.757, "Pa"),
        "µm/m" | "um/m" | "µε" | "ue" | "µD" | "µstrain" => (Strain, 1e-6, "m/m"),
        "mm/m" => (Strain, 1e-3, "m/m"),
        "m/m" => (Strain, 1.0, "m/m"),
        "rpm" | "1/min" | "U/min" | "min-1" | "min^-1" => (RotationalSpeed, 1.0 / 60.0, "1/s"),
        "Hz" => (Frequency, 1.0, "Hz"),
        "kHz" => (Frequency, 1e3, "Hz"),
        _ => (Unknown, 1.0, ""),
    }
}

pub fn quantity(unit: &str) -> Quantity {
    classify(unit).0
}

/// Umrechnungsfaktor von `unit` nach `target` innerhalb derselben Größe (z. B. g → mm/s² nicht,
/// aber mm/s → m/s). `None` bei unterschiedlichen Größen.
pub fn convert_factor(unit: &str, target: &str) -> Option<f64> {
    let (q1, f1, _) = classify(unit);
    let (q2, f2, _) = classify(target);
    (q1 == q2 && q1 != Quantity::Unknown).then_some(f1 / f2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classification() {
        assert_eq!(quantity("g"), Quantity::Acceleration);
        assert_eq!(quantity("m/s^2"), Quantity::Acceleration);
        assert_eq!(quantity("[mm/s]"), Quantity::Velocity);
        assert_eq!(quantity("µm/m"), Quantity::Strain);
        assert_eq!(quantity("mA"), Quantity::Current);
        assert!((convert_factor("mm/s", "m/s").unwrap() - 1e-3).abs() < 1e-15);
        assert!((convert_factor("g", "m/s²").unwrap() - G0).abs() < 1e-12);
        assert!(convert_factor("V", "A").is_none());
    }
}
