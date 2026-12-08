//! Einheiten-Behandlung.
//!
//! Kernproblem der alten Python-Version: Die Zeitachse einer IMC-Datei steht in der
//! Einheit des Messgeräts (z. B. `dx = 0.1` mit Einheit `ms`). Wurde das als Sekunden
//! interpretiert oder ganz ignoriert (feste 1000 Hz), waren alle Frequenzen, Zeiten und
//! Driftwerte um Faktor 1000 falsch. Hier wird jede Zeiteinheit explizit in Sekunden
//! umgerechnet.

/// Faktor, mit dem ein Wert in `unit` multipliziert werden muss, um Sekunden zu erhalten.
/// `None`, wenn die Einheit keine Zeiteinheit ist (z. B. `Hz` bei Spektren).
pub fn time_unit_to_seconds(unit: &str) -> Option<f64> {
    let u = normalize_token(unit);
    let f = match u.as_str() {
        "s" | "sec" | "sek" | "second" | "seconds" | "sekunde" | "sekunden" => 1.0,
        "ms" | "msec" | "msek" | "millisekunde" | "millisekunden" => 1e-3,
        "us" | "µs" | "μs" | "usec" | "mikrosekunde" | "mikrosekunden" => 1e-6,
        "ns" | "nsec" => 1e-9,
        "min" | "minute" | "minuten" => 60.0,
        "h" | "std" | "stunde" | "stunden" => 3600.0,
        "d" | "tag" | "tage" => 86400.0,
        _ => return None,
    };
    Some(f)
}

/// Erkennt eine Zeiteinheit in einem Spaltenkopf wie `Zeit [ms]`, `t_ms`, `time (s)`.
pub fn detect_time_unit_in_header(header: &str) -> Option<(String, f64)> {
    // 1) Einheit in Klammern
    for (open, close) in [('[', ']'), ('(', ')'), ('{', '}')] {
        if let (Some(a), Some(b)) = (header.find(open), header.rfind(close))
            && b > a
        {
            let inner = &header[a + open.len_utf8()..b];
            if let Some(f) = time_unit_to_seconds(inner) {
                return Some((inner.trim().to_string(), f));
            }
        }
    }
    // 2) Suffix nach Trennzeichen: t_ms, time-us, Zeit/s
    for sep in ['_', '-', '/', ' ', '.'] {
        if let Some(pos) = header.rfind(sep) {
            let tail = &header[pos + sep.len_utf8()..];
            if let Some(f) = time_unit_to_seconds(tail) {
                return Some((tail.trim().to_string(), f));
            }
        }
    }
    None
}

/// Prüft, ob ein Spaltenkopf wie eine Zeitachse aussieht.
pub fn looks_like_time_header(header: &str) -> bool {
    let h = header.trim().to_lowercase();
    let base = h.split(['[', '(', '_', ' ', '/']).next().unwrap_or("");
    matches!(base, "t" | "time" | "zeit" | "timestamp" | "zeitstempel" | "x" | "sec" | "s")
}

/// Bekannte physikalische Basiseinheiten, bei denen SI-Präfixe sicher interpretiert
/// werden können. `g` ist absichtlich nicht enthalten (Gramm oder Erdbeschleunigung?).
const PREFIXABLE_BASES: &[&str] = &[
    "V", "A", "W", "N", "Pa", "Hz", "m", "Ohm", "Ω", "F", "Nm", "m/s", "m/s²", "m/s^2", "m/s2", "bar", "J", "C",
];

/// Liefert `(Faktor, Basiseinheit)` für Einheiten mit SI-Präfix, z. B. `mV -> (1e-3, V)`.
/// Nur für Einheiten in [`PREFIXABLE_BASES`]; sonst `None`.
pub fn si_prefix_split(unit: &str) -> Option<(f64, String)> {
    let u = unit.trim();
    if u.is_empty() {
        return None;
    }
    if PREFIXABLE_BASES.contains(&u) {
        return Some((1.0, u.to_string()));
    }
    let prefixes: [(&str, f64); 9] = [
        ("p", 1e-12),
        ("n", 1e-9),
        ("µ", 1e-6),
        ("μ", 1e-6),
        ("u", 1e-6),
        ("m", 1e-3),
        ("k", 1e3),
        ("M", 1e6),
        ("G", 1e9),
    ];
    for (p, f) in prefixes {
        if let Some(rest) = u.strip_prefix(p)
            && PREFIXABLE_BASES.contains(&rest)
        {
            return Some((f, rest.to_string()));
        }
    }
    None
}

/// Kleinbuchstaben, Leerzeichen entfernt, Klammern entfernt.
fn normalize_token(s: &str) -> String {
    s.trim().trim_matches(|c| matches!(c, '[' | ']' | '(' | ')' | '{' | '}')).trim().to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_units() {
        assert_eq!(time_unit_to_seconds("s"), Some(1.0));
        assert_eq!(time_unit_to_seconds(" ms "), Some(1e-3));
        assert_eq!(time_unit_to_seconds("µs"), Some(1e-6));
        assert_eq!(time_unit_to_seconds("Hz"), None);
    }

    #[test]
    fn header_detection() {
        assert_eq!(detect_time_unit_in_header("Zeit [ms]").unwrap().1, 1e-3);
        assert_eq!(detect_time_unit_in_header("t_us").unwrap().1, 1e-6);
        assert_eq!(detect_time_unit_in_header("time (s)").unwrap().1, 1.0);
        assert!(detect_time_unit_in_header("Kraft [N]").is_none());
        assert!(looks_like_time_header("Zeit [ms]"));
        assert!(looks_like_time_header("t"));
        assert!(!looks_like_time_header("xl"));
    }

    #[test]
    fn time_unit_suffix_uses_original_unicode_byte_offsets() {
        for header in ["Ω_ms", "Ω_ms", "İ [ms]", "İ_ms", "K_ms"] {
            assert_eq!(detect_time_unit_in_header(header), Some(("ms".into(), 1e-3)));
        }
    }

    #[test]
    fn prefixes() {
        assert_eq!(si_prefix_split("mV"), Some((1e-3, "V".into())));
        assert_eq!(si_prefix_split("V"), Some((1.0, "V".into())));
        assert_eq!(si_prefix_split("kN"), Some((1e3, "N".into())));
        assert_eq!(si_prefix_split("mbar"), Some((1e-3, "bar".into())));
        assert_eq!(si_prefix_split("g"), None);
    }
}
