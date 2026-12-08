//! End-to-End-Durchlauf ohne Oberfläche:
//! Demo-RAW schreiben → über den normalen Import laden → Analysen → alle Exporte.
//!
//! cargo run --release --example demo_report -- <Zielordner>

use std::path::PathBuf;

use anyhow::Result;
use scientific_suite::analysis::{
    Signal, electrical, events, fatigue, frequency, norms, statistics, timedomain, timefreq,
    vibration::{self, BearingGeometry, SpeedSource},
};
use scientific_suite::data::Dataset;
use scientific_suite::demo;
use scientific_suite::dsp::window::Window;
use scientific_suite::io::{self, Loaded};
use scientific_suite::report::{
    self, Table, Value,
    document::{ReportData, ReportMeta},
};

fn sig(ds: &Dataset, name: &str) -> Result<Signal> {
    Signal::from_channel(ds.find(name).ok_or_else(|| anyhow::anyhow!("Kanal {name} fehlt"))?, None)
}

fn main() -> Result<()> {
    let dir = PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| ".".into()));
    std::fs::create_dir_all(&dir)?;
    let raw = dir.join("Demo_Pruefstand.raw");
    std::fs::write(&raw, demo::demo_raw())?;

    let Loaded::Dataset(ds, reports) = io::load(&raw)? else {
        anyhow::bail!("RAW nicht als IMC erkannt")
    };
    println!("Geladen: {} Kanäle", ds.channels.len());
    for r in &reports {
        println!(
            "  {:<22} {:>6} Werte  dx={} {}  fs={:?} Hz  Faktor={} Offset={}  {}",
            r.name, r.samples, r.dx_file, r.x_unit_file, r.sample_rate_hz, r.factor, r.offset, r.number_format
        );
    }

    let acc = sig(&ds, "Beschleunigung Lager")?;
    let u = sig(&ds, "Spannung L1")?;
    let i = sig(&ds, "Strom L1")?;
    let strain = sig(&ds, "Dehnung DMS1")?;
    let temp = sig(&ds, "Temperatur Lager")?;
    let tacho = ds.find("Tacho").unwrap();

    let mut sections = vec![
        statistics::statistics_table(&[acc.clone(), u.clone(), i.clone(), strain.clone(), temp.clone()]),
        timedomain::time_domain(&acc),
        frequency::fft_analysis(&acc, Window::Hann, 5)?,
        norms::iso_10816(&acc, norms::MachineClass::Iso10816_3Group2Rigid, 10.0)?,
        vibration::integration_analysis(&acc, 10.0, 1000.0)?,
        vibration::diagnostics(&acc),
        vibration::envelope_spectrum(
            &acc,
            (2000.0, 5000.0),
            Some(demo::DEMO_SHAFT_HZ),
            Some(BearingGeometry {
                rolling_elements: demo::DEMO_BALLS,
                ball_diameter: demo::DEMO_BALL_D,
                pitch_diameter: demo::DEMO_PITCH_D,
                contact_angle_deg: 0.0,
            }),
        )?,
        vibration::order_analysis(
            &acc,
            SpeedSource::Tacho {
                values: &tacho.values,
                pulses_per_rev: 1.0,
                level: None,
            },
            10.0,
        )?,
        timefreq::spectrogram(&acc, 1024, 50.0),
        electrical::ac_analysis(&u, 50)?,
        electrical::ac_analysis(&i, 50)?,
        electrical::power_analysis(&u, &i)?,
        fatigue::rainflow_analysis(
            &strain,
            32,
            Some(fatigue::SnCurve {
                slope: 5.0,
                s_ref: 1000.0,
                n_ref: 2e6,
                endurance: None,
            }),
        ),
        events::threshold_events(&temp, 35.0, true, 0.0),
    ];
    sections.push(events::tacho_speed(&Signal::from_channel(tacho, None)?, 1.0, None)?.2);

    for s in &sections {
        println!("\n{}", s.to_text().lines().take(14).collect::<Vec<_>>().join("\n"));
    }

    let mut src = Table::new("Kanäle", &["Kanal", "Einheit", "Werte", "Abtastrate [Hz]", "Dauer [s]", "Zeiteinheit in Datei"]);
    for (c, r) in ds.channels.iter().zip(&reports) {
        src.push(vec![
            c.name.clone().into(),
            c.unit.clone().into(),
            c.len().into(),
            Value::Num(c.sample_rate().unwrap_or(f64::NAN)),
            c.duration().into(),
            r.x_unit_file.clone().into(),
        ]);
    }
    let data = ReportData {
        meta: ReportMeta {
            title: "Prüfstandsmessung Lager 6205".into(),
            subtitle: "Schwingung, Netzqualität und Betriebsfestigkeit".into(),
            author: "Didi".into(),
            project: "Demo".into(),
            test_object: "Antrieb A1, Lager B-Seite".into(),
            date: chrono::Local::now().format("%d.%m.%Y").to_string(),
            comment: "Automatisch erzeugte Beispielmessung".into(),
            ..Default::default()
        },
        sources: vec![src],
        sections,
        options: Default::default(),
    };
    for ext in ["pdf", "docx", "pptx", "xlsx", "txt"] {
        let p = dir.join(format!("Demo_Bericht.{ext}"));
        let t = std::time::Instant::now();
        report::export(&data, &p)?;
        println!(
            "{} ({} kB, {:.1} s)",
            p.display(),
            std::fs::metadata(&p)?.len() / 1024,
            t.elapsed().as_secs_f64()
        );
    }
    report::xlsx::export_dataset(&ds, &dir.join("Demo_Messdaten.xlsx"))?;
    Ok(())
}
