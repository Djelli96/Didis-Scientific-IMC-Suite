//! Zerlegt eine IMC-RAW-Datei in ihre Keys.
//!
//! Syntax eines Keys: `|XY,<version>,<länge>,<inhalt>;`
//! * `X` ist `C` (kritisch) oder `N` (unkritisch), `Y` ein Buchstabe.
//! * `<länge>` = Anzahl Bytes des Inhalts **nach** dem Komma hinter der Länge,
//!   **ohne** das abschließende `;`.
//!
//! Wichtig: Das Ende eines Keys wird ausschließlich über die Länge bestimmt. Der
//! `CS`-Key enthält Binärdaten, in denen beliebige Bytes (auch `|` oder `;`) vorkommen.
//! Ein Parser, der nach Trennzeichen sucht oder die Datei als Text/CSV liest, liefert
//! dort Datenmüll – genau das ist in der alten Python-Version passiert.

use anyhow::{Result, bail};

#[derive(Clone, Debug)]
pub struct RawKey<'a> {
    /// z. B. `*b"CS"`
    pub name: [u8; 2],
    pub version: u32,
    /// Byte-Offset des `|` in der Datei
    pub offset: usize,
    /// Absoluter Byte-Offset des ersten Inhaltsbytes
    pub content_offset: usize,
    pub content: &'a [u8],
}

impl RawKey<'_> {
    pub fn name_str(&self) -> String {
        String::from_utf8_lossy(&self.name).into_owned()
    }

    pub fn is_critical(&self) -> bool {
        self.name[0] == b'C'
    }
}

/// Prüft, ob der Puffer wie eine IMC-RAW-Datei beginnt (`|CF,`).
pub fn looks_like_imc(buf: &[u8]) -> bool {
    let start = buf.iter().position(|b| !b.is_ascii_whitespace()).unwrap_or(buf.len());
    buf[start..].starts_with(b"|CF,")
}

/// Zerlegt den Puffer in Keys. Warnungen (z. B. fehlendes `;`) werden gesammelt.
pub fn tokenize(buf: &[u8]) -> Result<(Vec<RawKey<'_>>, Vec<String>)> {
    let mut keys = Vec::new();
    let mut warnings = Vec::new();
    let mut pos = 0usize;

    while pos < buf.len() {
        // Zwischen Keys sind CR/LF/Leerzeichen erlaubt
        if buf[pos].is_ascii_whitespace() || buf[pos] == 0 {
            pos += 1;
            continue;
        }
        if buf[pos] != b'|' {
            // Unerwartetes Byte: bis zum nächsten plausiblen Key-Anfang vorspulen
            match find_next_key_start(buf, pos) {
                Some(next) => {
                    warnings.push(tr_fmt!(
                        "Unerwartete Bytes an Position {pos}..{next} übersprungen (Datei evtl. beschädigt)",
                        "Unexpected bytes at {pos}..{next} skipped; the file may be damaged"
                    ));
                    pos = next;
                    continue;
                }
                None => {
                    if keys.is_empty() {
                        bail!(tr!(
                            "Keine IMC-Keys gefunden – keine gültige IMC-RAW-Datei",
                            "No IMC keys found; this is not a valid IMC RAW file"
                        ));
                    }
                    warnings.push(tr_fmt!(
                        "{} Bytes am Dateiende ignoriert",
                        "Ignored {} bytes at the end of the file",
                        buf.len() - pos
                    ));
                    break;
                }
            }
        }

        let offset = pos;
        if pos + 4 > buf.len() {
            warnings.push(tr!("Abgeschnittener Key am Dateiende ignoriert", "Ignored a truncated key at the end of the file").into());
            break;
        }
        let name = [buf[pos + 1], buf[pos + 2]];
        let header = (|| -> Result<_> {
            anyhow::ensure!(
                buf[pos + 3] == b',' && matches!(name[0], b'C' | b'N') && name[1].is_ascii_alphabetic(),
                tr!("Ungültige Key-Kennung", "Invalid key identifier")
            );
            let mut p = pos + 4;
            let version = u32::try_from(read_int(buf, &mut p)?)?;
            let length = read_int(buf, &mut p)?;
            Ok((version, length, p))
        })();
        let (version, length, content_offset) = match header {
            Ok(header) => header,
            Err(error) => {
                let next = find_next_key_start(buf, pos + 1).unwrap_or(buf.len());
                let warning = tr_fmt!(
                    "Ungültiger Key-Kopf an Position {pos}: {error}; Bytes bis {next} übersprungen",
                    "Invalid key header at position {pos}: {error}; skipped bytes up to {next}"
                );
                if keys.is_empty() && next == buf.len() {
                    bail!(warning);
                }
                warnings.push(warning);
                pos = next;
                continue;
            }
        };
        let available = buf.len() - content_offset;
        if length > available as u64 {
            warnings.push(tr_fmt!(
                "Key {} @ {offset}: Länge {length} überschreitet das Dateiende – Datei unvollständig, gekürzt.",
                "Key {} @ {offset}: length {length} exceeds the end of the file; the truncated key was shortened.",
                show(&name)
            ));
        }
        let end = content_offset + length.min(available as u64) as usize;
        let content = &buf[content_offset..end];
        keys.push(RawKey {
            name,
            version,
            offset,
            content_offset,
            content,
        });

        pos = end;
        if pos < buf.len() {
            if buf[pos] == b';' {
                pos += 1;
            } else {
                warnings.push(tr_fmt!(
                    "Key {} @ {offset}: kein ';' am Ende des Keys",
                    "Key {} @ {offset}: missing final ';'",
                    show(&name)
                ));
            }
        }
    }
    Ok((keys, warnings))
}

/// Liest eine (ggf. mit Leerzeichen aufgefüllte) Ganzzahl bis zum nächsten Komma und
/// setzt `p` hinter das Komma.
fn read_int(buf: &[u8], p: &mut usize) -> Result<u64> {
    let start = *p;
    while *p < buf.len() && buf[*p] != b',' {
        if *p - start > 24 {
            bail!(tr!("Feld zu lang", "Field is too long"));
        }
        *p += 1;
    }
    if *p >= buf.len() {
        bail!(tr!("Unerwartetes Dateiende", "Unexpected end of file"));
    }
    let s = std::str::from_utf8(&buf[start..*p])?.trim();
    *p += 1; // Komma
    Ok(s.parse::<u64>()?)
}

fn find_next_key_start(buf: &[u8], from: usize) -> Option<usize> {
    (from..buf.len().saturating_sub(4)).find(|&i| buf[i] == b'|' && matches!(buf[i + 1], b'C' | b'N') && buf[i + 2].is_ascii_alphabetic() && buf[i + 3] == b',')
}

fn show(name: &[u8; 2]) -> String {
    String::from_utf8_lossy(name).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn malformed_key_headers_are_skipped_with_warnings_before_next_key() {
        let (keys, warnings) = tokenize(b"|CF,2,1,1;|?Z,1,5,wrong;|CN,error,5,wrong;|CK,1,3,1,1;").unwrap();
        let names = keys.iter().map(RawKey::name_str).collect::<Vec<_>>();
        assert_eq!(names, ["CF", "CK"]);
        assert_eq!(warnings.len(), 2);
        assert!(warnings.iter().all(|message| message.contains("Key-Kopf") || message.contains("key header")));
    }

    #[test]
    fn length_excludes_semicolon_and_binary_is_skipped() {
        // CS-Inhalt enthält '|', ';' und ',' als Binärdaten
        let mut f = b"|CF,2,1,1;|CK,1,3,1,1;\r\n|CS,1,7,1,".to_vec();
        f.extend_from_slice(b"|;,|N");
        f.extend_from_slice(b";|CK,1,3,1,1;");
        let (keys, warn) = tokenize(&f).unwrap();
        assert!(warn.is_empty(), "{warn:?}");
        let names: Vec<String> = keys.iter().map(|k| k.name_str()).collect();
        assert_eq!(names, ["CF", "CK", "CS", "CK"]);
        assert_eq!(keys[1].content, b"1,1");
        assert_eq!(keys[2].content, b"1,|;,|N");
    }

    #[test]
    fn detects_imc() {
        assert!(looks_like_imc(b"  |CF,2,1,1;"));
        assert!(!looks_like_imc(b"Zeit;Wert\n"));
    }

    #[test]
    fn oversized_length_is_truncated_to_available_bytes() {
        let (keys, warnings) = tokenize(b"|CF,2,18446744073709551615,1").unwrap();
        assert_eq!(keys[0].content, b"1");
        assert_eq!(warnings.len(), 1);
    }
}
