//! Lesen der Parameter eines Keys.
//!
//! Zahlenfelder sind durch Kommas getrennt und dürfen mit Leerzeichen aufgefüllt sein.
//! Textfelder sind **längenpräfixiert** (`5,Kanal`) und dürfen selbst Kommas enthalten –
//! sie dürfen daher nicht per `split(',')` gelesen werden.

use anyhow::{Result, anyhow, bail};

pub struct Fields<'a> {
    data: &'a [u8],
    pos: usize,
    key: &'static str,
}

impl<'a> Fields<'a> {
    pub fn new(data: &'a [u8], key: &'static str) -> Self {
        Self { data, pos: 0, key }
    }

    pub fn at_end(&self) -> bool {
        self.pos >= self.data.len()
    }

    /// Rohfeld bis zum nächsten Komma (oder Ende).
    pub fn raw(&mut self) -> Result<&'a [u8]> {
        if self.pos > self.data.len() {
            bail!("{}: zu wenige Parameter", self.key);
        }
        let start = self.pos;
        let end = self.data[start..].iter().position(|&b| b == b',').map(|i| start + i).unwrap_or(self.data.len());
        self.pos = end + 1;
        Ok(&self.data[start..end])
    }

    pub fn text_field(&mut self) -> Result<String> {
        let raw = self.raw()?;
        Ok(String::from_utf8_lossy(raw).trim().to_string())
    }

    pub fn int(&mut self) -> Result<i64> {
        let key = self.key;
        let s = self.text_field()?;
        if s.is_empty() {
            return Ok(0);
        }
        s.parse::<i64>()
            .map_err(|e| anyhow!(tr_fmt!("{key}: Ganzzahl '{s}' ungültig: {e}", "{key}: invalid integer '{s}': {e}")))
    }

    pub fn uint(&mut self) -> Result<u64> {
        let key = self.key;
        let v = self.int()?;
        u64::try_from(v).map_err(|_| anyhow!("{key}: negativer Wert {v}"))
    }

    pub fn usize(&mut self) -> Result<usize> {
        let value = self.uint()?;
        usize::try_from(value).map_err(|_| anyhow!("{}", tr_fmt!("{}: Wert {value} zu groß", "{}: value {value} is too large", self.key)))
    }

    pub fn float(&mut self) -> Result<f64> {
        let key = self.key;
        let s = self.text_field()?;
        if s.is_empty() {
            return Ok(0.0);
        }
        // Manche Geräte schreiben Dezimalkomma nicht – aber sicherheitshalber 'D'-Exponent (Fortran) zulassen
        let s2 = s.replace(['D', 'd'], "E");
        s2.parse::<f64>()
            .map_err(|e| anyhow!(tr_fmt!("{key}: Zahl '{s}' ungültig: {e}", "{key}: invalid number '{s}': {e}")))
    }

    /// Längenpräfixierter Text: `<länge>,<bytes>`; danach folgt ggf. ein Komma.
    pub fn sized_text(&mut self) -> Result<String> {
        let key = self.key;
        let len = self.usize()?;
        let start = self.pos;
        let bytes = self.data.get(start..).and_then(|remaining| remaining.get(..len)).ok_or_else(|| {
            anyhow!(tr_fmt!(
                "{key}: Textlänge {len} überschreitet den Key-Inhalt",
                "{key}: text length {len} exceeds the key length"
            ))
        })?;
        self.pos = start + len;
        if self.pos < self.data.len() && self.data[self.pos] == b',' {
            self.pos += 1;
        }
        Ok(decode_text(bytes))
    }

    /// Optionales Zahlenfeld (für Felder, die nur in neueren Versionen existieren).
    pub fn opt_float(&mut self) -> Option<f64> {
        if self.at_end() { None } else { self.float().ok() }
    }

    pub fn opt_int(&mut self) -> Option<i64> {
        if self.at_end() { None } else { self.int().ok() }
    }

    /// Restliche Bytes ab aktueller Position.
    pub fn rest(&self) -> &'a [u8] {
        if self.pos >= self.data.len() { &[] } else { &self.data[self.pos..] }
    }

    pub fn position(&self) -> usize {
        self.pos
    }

    pub fn skip_bytes(&mut self, n: usize) {
        self.pos = self.pos.saturating_add(n).min(self.data.len());
        if self.pos < self.data.len() && self.data[self.pos] == b',' {
            self.pos += 1;
        }
    }
}

/// Texte in IMC-Dateien sind meist Windows-1252 (siehe NL-Key). Gültiges UTF-8 wird
/// bevorzugt, sonst wird als Windows-1252 dekodiert (Umlaute bleiben korrekt).
pub fn decode_text(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => encoding_rs::WINDOWS_1252.decode(bytes).0.into_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sized_text_with_comma() {
        let mut f = Fields::new(b"0,0,0,5,a,b,c,3,xyz", "CN");
        assert_eq!(f.int().unwrap(), 0);
        assert_eq!(f.int().unwrap(), 0);
        assert_eq!(f.int().unwrap(), 0);
        assert_eq!(f.sized_text().unwrap(), "a,b,c");
        assert_eq!(f.sized_text().unwrap(), "xyz");
        assert!(f.at_end());
    }

    #[test]
    fn padded_numbers() {
        let mut f = Fields::new(b"  5.0000000000000001E-03,1,   2", "CD");
        assert!((f.float().unwrap() - 0.005).abs() < 1e-15);
        assert_eq!(f.int().unwrap(), 1);
        assert_eq!(f.int().unwrap(), 2);
    }

    #[test]
    fn cp1252_umlaut() {
        assert_eq!(decode_text(&[0x44, 0x72, 0xFC, 0x63, 0x6B]), "Drück");
    }
}
