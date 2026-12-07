//! imc-info – zeigt, wie Didi's Scientific IMC Suite eine imc-RAW-Datei liest.
//!
//! Aufruf:  imc-info <datei.raw> [--keys] [--values N]
//!
//! Gibt je Kanal aus: Einheit, Werte, dx mit Original-Zeiteinheit, Abtastrate in Hz,
//! Zahlenformat, Skalierfaktor/Offset und Min/Max/Mittelwert der physikalischen Werte.
//! Damit lässt sich eine Datei schnell gegen imc FAMOS / imc STUDIO prüfen.

use std::path::PathBuf;
use std::process::ExitCode;

use scientific_suite::io::imc;
use scientific_suite::report::fmt_num;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args.iter().any(|a| a == "-h" || a == "--help") {
        eprintln!("imc-info – Diagnose für imc-RAW-Dateien ({})", scientific_suite::APP_NAME);
        eprintln!("Aufruf: imc-info <datei.raw> [--keys] [--values N]");
        return ExitCode::from(2);
    }
    let path = PathBuf::from(&args[0]);
    let show_keys = args.iter().any(|a| a == "--keys");
    let n_values: usize = args
        .iter()
        .position(|a| a == "--values")
        .and_then(|i| args.get(i + 1))
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);

    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("Datei kann nicht gelesen werden: {e}");
            return ExitCode::FAILURE;
        }
    };
    if !imc::keys::looks_like_imc(&bytes) {
        eprintln!("Keine imc-RAW-Datei: beginnt nicht mit '|CF,'.");
        return ExitCode::FAILURE;
    }
    match imc::parse::parse_structure(&bytes) {
        Ok(f) => {
            println!("Datei      : {}", path.display());
            println!("Größe      : {} Bytes", bytes.len());
            println!(
                "Format     : CF-Version {}, Prozessor {} ({})",
                f.format_version,
                f.processor,
                if f.processor == 2 { "Big Endian" } else { "Little Endian" }
            );
            println!("Kanäle     : {}", f.groups.len());
            if show_keys {
                println!("\nKeys:");
                for (name, ver, off, len) in &f.key_list {
                    println!("  |{name},{ver}  @ {off:>10}  {len:>10} Bytes");
                }
            }
        }
        Err(e) => {
            eprintln!("Struktur nicht lesbar: {e:#}");
            return ExitCode::FAILURE;
        }
    }
    match imc::read_bytes(&bytes) {
        Ok((ds, reports)) => {
            println!();
            for (ch, r) in ds.channels.iter().zip(&reports) {
                let fin: Vec<f64> = ch.values.iter().copied().filter(|v| v.is_finite()).collect();
                let (mn, mx) = fin.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |a, v| (a.0.min(*v), a.1.max(*v)));
                let mean = fin.iter().sum::<f64>() / fin.len().max(1) as f64;
                println!("■ {}", ch.name);
                println!("    Einheit        : {}", if ch.unit.is_empty() { "–" } else { &ch.unit });
                println!("    Werte          : {}", r.samples);
                println!("    Zahlenformat   : {}", r.number_format);
                println!(
                    "    Skalierung     : phys = roh × {} + {}  ({})",
                    fmt_num(r.factor),
                    fmt_num(r.offset),
                    if r.scaled { "angewendet" } else { "nicht nötig" }
                );
                println!(
                    "    dx in Datei    : {} {}",
                    fmt_num(r.dx_file),
                    if r.x_unit_file.is_empty() { "(ohne Einheit)" } else { &r.x_unit_file }
                );
                println!(
                    "    Abtastrate     : {}",
                    r.sample_rate_hz.map(|f| format!("{} Hz", fmt_num(f))).unwrap_or_else(|| "–".into())
                );
                println!("    Start x0       : {} s", fmt_num(r.x0_seconds));
                println!("    Dauer          : {} s", fmt_num(ch.duration()));
                println!("    Min/Max/Mittel : {} / {} / {} {}", fmt_num(mn), fmt_num(mx), fmt_num(mean), ch.unit);
                if n_values > 0 {
                    let shown: Vec<String> = ch
                        .values
                        .iter()
                        .take(n_values)
                        .enumerate()
                        .map(|(i, v)| format!("t={} s: {}", fmt_num(ch.x_at(i)), fmt_num(*v)))
                        .collect();
                    println!("    Erste Werte    : {}", shown.join(" | "));
                }
            }
            if !ds.notes.is_empty() {
                println!("\nHinweise:");
                for n in &ds.notes {
                    println!("  - {n}");
                }
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("Fehler beim Lesen: {e:#}");
            ExitCode::FAILURE
        }
    }
}
