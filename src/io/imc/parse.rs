//! Interpretiert die Keys und baut die Kanalstruktur ([`ImcFile`]) auf.

use anyhow::Result;

use super::fields::Fields;
use super::keys::{RawKey, tokenize};
use super::model::*;

pub fn parse_structure(buf: &[u8]) -> Result<ImcFile> {
    let (keys, warnings) = tokenize(buf)?;
    let mut file = ImcFile {
        warnings,
        ..Default::default()
    };
    let mut current_group_name = String::new();
    let mut pending_cd: Option<CdInfo> = None;
    let mut pending_nt: Option<TriggerTime> = None;

    for key in &keys {
        file.key_list.push((key.name_str(), key.version, key.offset, key.content.len()));
        if let Err(e) = handle_key(&mut file, key, &mut current_group_name, &mut pending_cd, &mut pending_nt) {
            let msg = format!("Key {} @ {}: {e}", key.name_str(), key.offset);
            if key.is_critical() && matches!(&key.name, b"CP" | b"Cb" | b"CS" | b"CD") {
                anyhow::bail!(msg);
            }
            file.warnings.push(msg);
        }
    }
    if file.groups.is_empty() {
        anyhow::bail!(tr!("Die Datei enthält keine Kanäle (kein CG-Key)", "The file contains no channels (no CG key)"));
    }
    Ok(file)
}

fn handle_key(
    file: &mut ImcFile,
    key: &RawKey<'_>,
    group_name: &mut String,
    pending_cd: &mut Option<CdInfo>,
    pending_nt: &mut Option<TriggerTime>,
) -> Result<()> {
    match &key.name {
        b"CF" => {
            file.format_version = key.version;
            let mut f = Fields::new(key.content, "CF");
            file.processor = f.int().unwrap_or(1);
        }
        b"CK" => {
            let mut f = Fields::new(key.content, "CK");
            let _ = f.int();
            if f.int().unwrap_or(1) != 1 {
                file.warnings.push("CK: Datei wurde nicht korrekt abgeschlossen (Messung abgebrochen?)".into());
            }
        }
        b"NO" => {
            let mut f = Fields::new(key.content, "NO");
            let origin = f.int()?;
            let generator = f.sized_text().unwrap_or_default();
            file.origin = Some(format!("{} ({})", generator, if origin == 1 { "berechnet" } else { "Original" }));
        }
        b"NL" => {
            let mut f = Fields::new(key.content, "NL");
            file.codepage = Some(f.text_field()?);
        }
        b"CB" => {
            let mut f = Fields::new(key.content, "CB");
            let _idx = f.int()?;
            *group_name = f.sized_text().unwrap_or_default();
        }
        b"CT" => {
            let mut f = Fields::new(key.content, "CT");
            let _idx = f.int()?;
            let name = f.sized_text().unwrap_or_default();
            let text = f.sized_text().unwrap_or_default();
            if let Some(g) = file.groups.last_mut() {
                g.texts.push(format!("{name}: {text}"));
            }
        }
        b"CG" => {
            let mut f = Fields::new(key.content, "CG");
            let cg = CgInfo {
                n_components: f.int()?,
                field_type: f.int()?,
                dimension: f.int().unwrap_or(1),
            };
            file.groups.push(ChannelGroup {
                cg: Some(cg),
                cd: pending_cd.take(),
                trigger: pending_nt.take().or(file.global_trigger),
                group_name: group_name.clone(),
                ..Default::default()
            });
        }
        b"CD" => {
            let mut f = Fields::new(key.content, "CD");
            let mut cd = CdInfo {
                version: key.version,
                dx: f.float()?,
                calibrated: f.int()? == 1,
                unit: f.sized_text()?,
                ..Default::default()
            };
            if key.version >= 2 {
                let _reduction = f.opt_int();
                let _multi_events = f.opt_int();
                let _sort_buffer = f.opt_int();
                cd.x0 = f.opt_float();
                cd.pretrigger_application = f.opt_int();
            }
            match file.groups.last_mut() {
                Some(g) if g.cd.is_none() && g.components.is_empty() => g.cd = Some(cd),
                _ => *pending_cd = Some(cd),
            }
        }
        b"NT" => {
            let mut f = Fields::new(key.content, "NT");
            let t = TriggerTime {
                day: f.int()?,
                month: f.int()?,
                year: f.int()?,
                hour: f.int()?,
                minute: f.int()?,
                second: f.float()?,
            };
            match file.groups.last_mut() {
                Some(g) if g.components.is_empty() => g.trigger = Some(t),
                Some(_) => *pending_nt = Some(t),
                None => file.global_trigger = Some(t),
            }
        }
        b"CC" => {
            let mut f = Fields::new(key.content, "CC");
            let index = f.int()?;
            let digital = f.int().unwrap_or(1) == 2;
            let g = current_group(file)?;
            g.components.push(Component {
                index,
                digital,
                ..Default::default()
            });
        }
        b"CP" => {
            let mut f = Fields::new(key.content, "CP");
            let cp = CpInfo {
                buffer_ref: f.int()?,
                bytes: f.usize()?,
                number_format: f.int()?,
                significant_bits: f.int()?,
                mask: f.int().unwrap_or(0),
                offset: f.int().unwrap_or(0),
                subsequent_samples: f.int().unwrap_or(1),
                distance_bytes: f.int().unwrap_or(0),
            };
            current_component(file)?.cp = Some(cp);
        }
        b"Cb" => {
            let buffers = parse_cb(key.content)?;
            current_component(file)?.buffers.extend(buffers);
        }
        b"CR" => {
            let mut f = Fields::new(key.content, "CR");
            let cr = CrInfo {
                transform: f.int()? == 1,
                factor: f.float()?,
                offset: f.float()?,
                calibrated: f.int().unwrap_or(0) == 1,
                unit: f.sized_text().unwrap_or_default(),
            };
            current_component(file)?.cr = Some(cr);
        }
        b"CN" => {
            let mut f = Fields::new(key.content, "CN");
            let _group_index = f.int()?;
            let _reserved = f.int()?;
            let index_bit = f.int()?;
            let name = f.sized_text()?;
            let comment = f.sized_text().unwrap_or_default();
            let g = current_group(file)?;
            g.name = name;
            g.comment = comment;
            g.is_digital = index_bit == 1;
        }
        b"CS" => {
            // Inhalt: "<index>,<binärdaten>"
            let comma = key.content.iter().position(|&b| b == b',').ok_or_else(|| anyhow::anyhow!("CS ohne Index"))?;
            let index: i64 = std::str::from_utf8(&key.content[..comma])?.trim().parse()?;
            file.sample_blocks.push(SampleBlock {
                index,
                data_offset: key.content_offset + comma + 1,
                data_len: key.content.len() - comma - 1,
            });
        }
        // Darstellungs-/Zusatzinformationen ohne Einfluss auf die Messwerte
        b"ND" | b"NU" | b"Np" | b"NE" | b"CI" | b"Ca" | b"CZ" | b"CV" | b"Cv" | b"Ce" => {}
        other => {
            let name = String::from_utf8_lossy(other);
            if other[0] == b'C' {
                file.warnings.push(tr_fmt!(
                    "Unbekannter kritischer Key '{name}' ignoriert – bitte Ergebnis prüfen",
                    "Unknown critical key '{name}' ignored; check the results"
                ));
            }
        }
    }
    Ok(())
}

/// Cb: Anzahl Puffer, Bytes Userinfo, danach je Puffer
/// Ref, CS-Index, Offset, Größe, Offset 1. Wert, gefüllte Bytes, (res.), x0, AddTime, Userinfo[, NewEvent]
fn parse_cb(content: &[u8]) -> Result<Vec<BufferInfo>> {
    let mut f = Fields::new(content, "Cb");
    let n = f.usize()?;
    let user_bytes = f.usize()?;
    anyhow::ensure!(n >= 1, "Cb ohne Puffer");
    // Ob ein NewEvent-Feld folgt, lässt sich nur über die Feldanzahl erkennen
    // (bei Userinfo-Länge 0 eindeutig).
    let remaining_fields = f.rest().iter().filter(|&&b| b == b',').count() + 1;
    anyhow::ensure!(
        n <= remaining_fields / 9,
        tr_fmt!("Cb enthält weniger Felder als für {n} Puffer benötigt", "Cb has too few fields for {n} buffers")
    );
    let has_new_event = user_bytes == 0 && n.checked_mul(11) == Some(remaining_fields);

    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let b = BufferInfo {
            buffer_ref: f.int()?,
            sample_key_index: f.int()?,
            offset_in_cs: f.usize()?,
            size: f.usize()?,
            offset_first_sample: f.usize()?,
            filled_bytes: f.usize()?,
            x0: {
                let _reserved = f.int()?;
                f.float()?
            },
            add_time: f.float().unwrap_or(0.0),
        };
        out.push(b);
        if i + 1 < n {
            anyhow::ensure!(
                user_bytes <= f.rest().len(),
                tr!("Cb: Userinfo überschreitet den Key-Inhalt", "Cb: user information exceeds the key length")
            );
            f.skip_bytes(user_bytes);
            if has_new_event {
                let _ = f.int();
            }
        }
    }
    Ok(out)
}

fn current_group(file: &mut ImcFile) -> Result<&mut ChannelGroup> {
    if file.groups.is_empty() {
        file.warnings.push("Komponente vor dem ersten CG-Key – implizite Gruppe angelegt".into());
        file.groups.push(ChannelGroup::default());
    }
    Ok(file.groups.last_mut().unwrap())
}

fn current_component(file: &mut ImcFile) -> Result<&mut Component> {
    let needs_implicit = file.groups.last().map(|g| g.components.is_empty()).unwrap_or(true);
    if needs_implicit {
        file.warnings
            .push("CP/Cb/CR ohne vorangehenden CC-Key – implizite Komponente 1 angelegt".into());
        current_group(file)?.components.push(Component {
            index: 1,
            ..Default::default()
        });
    }
    Ok(file.groups.last_mut().unwrap().components.last_mut().unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multiple_buffers_with_empty_user_info() {
        let buffers = parse_cb(b"2,0,1,1,0,4,0,4,1,0,0,,2,1,4,4,0,4,1,2,0,").unwrap();
        assert_eq!(buffers.len(), 2);
        assert_eq!(buffers[1].buffer_ref, 2);
        assert_eq!(buffers[1].offset_in_cs, 4);
        assert_eq!(buffers[1].x0, 2.0);
    }

    #[test]
    fn buffer_count_cannot_exceed_available_fields() {
        assert!(parse_cb(b"100,0,1,1,0,4,0,4,1,0,0,").is_err());
    }
}
