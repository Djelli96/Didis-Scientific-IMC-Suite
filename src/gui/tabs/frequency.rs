//! Register „Frequenz“: Amplitudenspektrum, Leistungsdichte, Bandleistung,
//! Oktav-/Terzspektrum sowie Zeit-Frequenz-Darstellungen.

use eframe::egui;

use super::{combo, int, log_err, num, primary, run_tip, section};
use crate::analysis::{frequency, timefreq};
use crate::dsp::window::Window;
use crate::gui::app::App;

const SEGMENTS: [usize; 9] = [256, 512, 1024, 2048, 4096, 8192, 16384, 32768, 65536];

/// Bandgrenzen aus „0; 10; 100; 1000“ (Dezimalkomma erlaubt).
fn parse_edges(s: &str) -> anyhow::Result<Vec<f64>> {
    let mut v = Vec::new();
    for part in s.split([';', ' ', '\t', '\n']).map(str::trim).filter(|p| !p.is_empty()) {
        let x: f64 = part
            .replace(',', ".")
            .parse()
            .map_err(|_| anyhow::anyhow!("Bandgrenze „{part}“ ist keine Zahl"))?;
        anyhow::ensure!(x.is_finite() && x >= 0.0, "Bandgrenze „{part}“ muss endlich und nicht negativ sein");
        v.push(x);
    }
    anyhow::ensure!(v.len() >= 2, "Mindestens zwei Bandgrenzen angeben, getrennt durch Semikolon");
    anyhow::ensure!(v.windows(2).all(|w| w[1] > w[0]), "Bandgrenzen müssen aufsteigend sein");
    Ok(v)
}

pub fn params(ui: &mut egui::Ui, app: &mut App) {
    ui.horizontal_wrapped(|ui| {
        section(ui, "Spektrum");
        combo(ui, "fft-window", "Fenster", &mut app.state.p.window, &Window::ALL, Window::name);
        int(ui, "Harmonische", &mut app.state.p.n_harmonics, 0..=50);
        if run_tip(
            ui,
            "FFT-Amplitudenspektrum",
            "Einseitiges Amplitudenspektrum (Spitzenwert) mit Grundfrequenz und Harmonischen.\nFlatTop für genaue Amplituden, Hann für gute Frequenzauflösung.",
        ) {
            let (w, n) = (app.state.p.window, app.state.p.n_harmonics);
            if let Some(s) = primary(app) {
                app.analyze("FFT", move || Ok(vec![frequency::fft_analysis(&s, w, n)]));
            }
        }
    });
    ui.horizontal_wrapped(|ui| {
        section(ui, "Leistungsdichte");
        ui.label("Segmentlänge");
        let cur = app.state.p.nperseg;
        egui::ComboBox::from_id_salt("nperseg").selected_text(cur.to_string()).show_ui(ui, |ui| {
            for n in SEGMENTS {
                ui.selectable_value(&mut app.state.p.nperseg, n, n.to_string());
            }
        });
        num(ui, "Überlappung", &mut app.state.p.overlap_pct, 0.0..=95.0, 1.0, "%");
        if run_tip(ui, "PSD (Welch)", "Leistungsdichtespektrum in Einheit²/Hz, gemittelt über Segmente") {
            let (n, w) = (app.state.p.nperseg, app.state.p.window);
            if let Some(s) = primary(app) {
                app.analyze("PSD", move || Ok(vec![frequency::psd_analysis(&s, n, w)]));
            }
        }
        if run_tip(ui, "Spektrogramm", "Frequenzinhalt über der Zeit (Farbskala in dB)") {
            let (n, o) = (app.state.p.nperseg, app.state.p.overlap_pct);
            if let Some(s) = primary(app) {
                app.analyze("Spektrogramm", move || Ok(vec![timefreq::spectrogram(&s, n, o)]));
            }
        }
        if run_tip(ui, "STFT", "Kurzzeit-Fourier-Transformation (Betrag)") {
            let n = app.state.p.nperseg;
            if let Some(s) = primary(app) {
                app.analyze("STFT", move || Ok(vec![timefreq::stft(&s, n)]));
            }
        }
    });
    ui.horizontal_wrapped(|ui| {
        section(ui, "Bänder");
        ui.label("Bandgrenzen");
        ui.add(egui::TextEdit::singleline(&mut app.state.p.band_edges).desired_width(180.0))
            .on_hover_text("In Hz, getrennt durch Semikolon, z. B. 0; 10; 100; 1000");
        ui.label("Hz");
        if run_tip(ui, "Bandleistung", "Anteil der Signalleistung je Frequenzband") {
            match parse_edges(&app.state.p.band_edges) {
                Ok(edges) => {
                    if let Some(s) = primary(app) {
                        app.analyze("Bandleistung", move || Ok(vec![frequency::band_power(&s, &edges)]));
                    }
                }
                Err(e) => log_err(app, e),
            }
        }
        ui.separator();
        ui.label("Bandbreite");
        let f = app.state.p.octave_fraction;
        egui::ComboBox::from_id_salt("octave")
            .selected_text(if f == 1 { "Oktave".to_string() } else { format!("1/{f} Oktave") })
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut app.state.p.octave_fraction, 1, "Oktave");
                ui.selectable_value(&mut app.state.p.octave_fraction, 3, "1/3 Oktave (Terz)");
                ui.selectable_value(&mut app.state.p.octave_fraction, 6, "1/6 Oktave");
                ui.selectable_value(&mut app.state.p.octave_fraction, 12, "1/12 Oktave");
            });
        if run_tip(
            ui,
            "Oktav-/Terzspektrum",
            "Pegel in genormten relativen Bandbreiten (Mittenfrequenzen nach IEC 61260)",
        ) {
            let f = app.state.p.octave_fraction;
            if let Some(s) = primary(app) {
                app.analyze("Oktavspektrum", move || Ok(vec![frequency::octave_spectrum(&s, f)]));
            }
        }
    });
    ui.horizontal_wrapped(|ui| {
        section(ui, "Zeit-Frequenz");
        int(ui, "Wasserfall-Linien", &mut app.state.p.waterfall_lines, 5..=200);
        if run_tip(ui, "Wasserfall", "Spektren in gleichmäßigen Zeitabständen übereinander") {
            let (n, l) = (app.state.p.nperseg, app.state.p.waterfall_lines);
            if let Some(s) = primary(app) {
                app.analyze("Wasserfall", move || Ok(vec![timefreq::waterfall(&s, n, l)]));
            }
        }
        if run_tip(
            ui,
            "Wavelet (CWT)",
            "Kontinuierliche Wavelet-Transformation (Morlet) – gut für kurze, transiente Ereignisse",
        ) && let Some(s) = primary(app)
        {
            app.analyze("Wavelet", move || Ok(vec![timefreq::wavelet(&s)]));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::parse_edges;

    #[test]
    fn edges() {
        assert_eq!(parse_edges("0; 10,5; 100").unwrap(), vec![0.0, 10.5, 100.0]);
        assert!(parse_edges("10; 5").is_err());
        assert!(parse_edges("abc; 5").is_err());
        assert!(parse_edges("0; inf").is_err());
        assert!(parse_edges("-1; 5").is_err());
    }
}
