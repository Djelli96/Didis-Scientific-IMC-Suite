# Didi's Scientific IMC Suite

Desktop-Anwendung zur Auswertung von Messdaten aus imc-Messsystemen, geschrieben in Rust.
Sie liest imc-RAW-Dateien direkt, rechnet sie in physikalische Werte mit richtiger Zeitachse um
und erstellt fertige Prüfberichte.

## Warum?

Bei imc-RAW-Dateien entscheiden zwei Angaben darüber, ob die Ergebnisse stimmen: die Skalierung
der Rohwerte (`phys = roh × Faktor + Offset`) und die Zeiteinheit des Abtastintervalls
(s, ms, µs …). Werden sie ignoriert, stimmen Amplituden und Abtastraten nicht und damit auch
kein Spektrum. Die Suite liest beides aus der Datei und rechnet einheitlich in SI-Einheiten.

## Neu in 0.7.1

- Messdatenansicht mit großem Kurvenfenster, feinem Raster und Originalsample-Messcursorn A/B
- Gemessene Peak-Werte direkt im Diagramm, Stromstoßauswertung mit Pulsbreite, Ladung und I²t
- Powercurve / XY mit Messpunktwolke, Klassenmittel und Min/Max
- IMC2-Mehrkanalfelder, komplexe Komponenten, Metadaten, Kanaltrigger und exakte 64-Bit-Rohwerte
- Verifiziertes IMC3-Layout, JSON, HDF5 und Parquet; allgemeiner FAMOS-RAW-Export und Stapelkonvertierung
- Linux-DEB und Windows-MSI

Die geprüften Layouts und verbleibenden Grenzen sind in [FORMAT_SUPPORT.md](docs/FORMAT_SUPPORT.md) dokumentiert.

## Funktionen

**Import**
- imc-FAMOS-RAW (.raw/.dat) mit eigenem Parser: Skalierung, Zeiteinheit, Ringpuffer, XY-Kanäle
- CSV/TXT und Excel mit wählbarer Zeitspalte und Zeiteinheit
- Kommandozeilenwerkzeug `imc-info`, um eine RAW-Datei mit imc FAMOS / imc STUDIO abzugleichen

**Analysen**
- Zeitbereich und Statistik: Kennwerte, Verteilung, Spitzen, Trend, Hüllkurve, Autokorrelation
- Frequenzbereich: FFT, PSD (Welch), Oktav- und Terzbänder, Spektrogramm, STFT, Wavelet, Wasserfall
- Signalaufbereitung: nullphasige Filter (als neuer Kanal), Datenqualität, Ausreißer, Messunsicherheit nach GUM
- Korrelation: Pearson, Spearman, Kendall, Kreuzkorrelation mit Zeitversatz
- Schwingung: ISO 10816/20816, Integration a → v → s, Hüllkurvenanalyse mit
  Lagerschadensfrequenzen, Ordnungsanalyse mit Tachosignal, ISO 2631-1, DIN EN 60068
- Elektrik: Echt-Effektivwert, Oberschwingungen und THD, Wirk-, Blind- und Scheinleistung,
  cos φ, Welligkeit, Einschaltstrom
- Mechanik: Rainflow-Zählung (ASTM E1049) mit Wöhlerlinie und Schadenssumme nach Miner,
  Schwellwertereignisse, Drehzahl aus Tachoimpulsen, Sprungantwort, Kanalrechner für Formeln

Die Messgröße wird aus der Einheit erkannt (Beschleunigung, Geschwindigkeit, Weg, Spannung,
Strom, Leistung, Temperatur, Kraft, Druck, Dehnung, Drehzahl). So rechnet jede Analyse mit den
passenden Einheiten.

**Berichte**
- PDF, Word (.docx), PowerPoint (.pptx), Excel (.xlsx mit Diagrammen) und Text
- Mit Deckblatt, Inhaltsverzeichnis, Tabellen und Diagrammen
- Microsoft Office wird nicht benötigt

## Beispielbericht
<img width="900" height="1273" alt="Beispielbericht" src="https://github.com/user-attachments/assets/71c8024e-73ea-4cce-9330-9549fdcdbdc1" />

## Suite
<img width="1480" height="940" alt="Didis Suite 1" src="https://github.com/user-attachments/assets/ad2151ba-734b-4c13-8c0c-97e99de88dcc" />

## Demo-Downloads

- [PDF](https://github.com/user-attachments/files/35957928/Demo_Bericht.pdf)
- [Word](https://github.com/user-attachments/files/35957927/Demo_Bericht.docx)
- [PowerPoint](https://github.com/user-attachments/files/35957922/Demo_Bericht.pptx)
- [Excel-Bericht](https://github.com/user-attachments/files/35957924/Demo_Bericht.xlsx)
- [Excel-Messdaten](https://github.com/user-attachments/files/35957926/Demo_Messdaten.xlsx)
- [Text](https://github.com/user-attachments/files/35957923/Demo_Bericht.txt)

## Installer

[Linux-x64-Paket 0.7.1 herunterladen (.deb)](https://github.com/Djelli96/Didis-Scientific-IMC-Suite/releases/download/v0.7.1/didis-scientific-imc-suite_0.7.1_amd64.deb)

Linux-Paket bauen: `bash installer/build-linux.sh`. Die benötigten Bibliotheken und Mindest-GLIBC-Version stehen in den Paketabhängigkeiten.

## Windows-Installer

[Windows-x64-Installer 0.7.1 herunterladen (.msi)](https://github.com/Djelli96/Didis-Scientific-IMC-Suite/releases/download/v0.7.1/Didi-Scientific-IMC-Suite-Setup-0.7.1-x64.msi)
Für die Installation ist kein Rust nötig.

Installer selbst bauen (Windows, Rust MSVC-Toolchain und WiX 6):

```powershell
powershell -NoProfile -File installer/build.ps1
```

Die MSI-Datei landet in `target/installer`.


## Starten

Voraussetzung: [Rust](https://rustup.rs) (stable).

```sh
cargo run --release                                   # Oberfläche
cargo run --release --bin imc-info -- messung.raw     # RAW-Datei prüfen
cargo run --release --example demo_report -- ausgabe  # Beispielbericht in allen Formaten
cargo test --lib                                      # Tests
```

In der Oberfläche erzeugt „🧪 Beispieldatei“ eine Demo-Messung (Wälzlager, Netz, DMS, Temperatur)
als imc-RAW, mit der sich alle Register ausprobieren lassen.

Über das Sprachmenü in der Werkzeugleiste kannst du zwischen Deutsch und Englisch wechseln.
Mit `SUITE_LANGUAGE=en` startet die Oberfläche auf Englisch. Neu erzeugte Ergebnisse verwenden
die gewählte Sprache; vorhandene Ergebnisse und importierte Kanalnamen bleiben unverändert.

Unter Windows verwendet die Oberfläche standardmäßig OpenGL. Falls der Grafiktreiber
damit Probleme hat, lässt sich die Anwendung mit der Umgebungsvariable
`SUITE_RENDERER=wgpu` alternativ mit Wgpu starten.

## Aufbau

| Ordner | Inhalt |
|---|---|
| `src/io` | Import: imc-RAW-Parser, CSV/TXT, Excel |
| `src/data` | Datenmodell (Kanäle, Zeitachse in Sekunden, Einheiten) |
| `src/dsp` | Signalverarbeitung: FFT, Filter, Fenster, Welch, STFT, CWT, Hilbert, Integration |
| `src/analysis` | Fachliche Auswertungen (je Thema ein Modul) |
| `src/report` | Berichtsmodell, Diagramme, PDF/DOCX/PPTX/XLSX-Export |
| `src/gui` | egui-Oberfläche mit Registern und Hintergrundjobs |

## Lizenz

Apache License 2.0 – siehe [LICENSE](LICENSE).

## Hinweis

Kein offizielles Produkt der imc Test & Measurement GmbH. imc, imc FAMOS und imc STUDIO
sind Marken ihrer jeweiligen Inhaber.

---

# Didi's Scientific IMC Suite (English)

A desktop application written in Rust for analyzing measurement data from imc systems.
It reads imc RAW files directly, converts raw samples to physical values on the correct
time axis, and generates complete test reports.

## Why?

Two details determine whether an analysis of imc RAW files is accurate: how raw values are
scaled (`physical value = raw value × scale factor + offset`) and the time unit of the sampling
interval (s, ms, µs, etc.). Ignoring either leads to incorrect amplitudes or sampling rates,
and therefore incorrect spectra. The suite reads both from the file and consistently converts
values to SI units.

## New in 0.7.1

Original-sample A/B measurement cursors and peak labels, transient pulse metrics,
XY power curves, extended IMC2 metadata/component support, verified IMC3 layouts,
JSON/HDF5/Parquet interchange, FAMOS RAW export and batch conversion. See
[format support and limitations](docs/FORMAT_SUPPORT.md).

## Features

**Import**
- imc FAMOS RAW (.raw/.dat) with a dedicated parser: scaling, time units, ring buffers, and XY channels
- CSV/TXT and Excel with a configurable time column and time unit
- The `imc-info` command-line tool for cross-checking RAW files against imc FAMOS / imc STUDIO

**Analysis**
- Time domain and statistics: descriptive statistics, distributions, peaks, trends, envelopes, and autocorrelation
- Frequency domain: FFT, PSD (Welch), octave and one-third-octave bands, spectrograms, STFT, wavelets, and waterfall plots
- Signal conditioning: zero-phase filtering (output to a new channel), data quality, outlier detection, and measurement uncertainty according to the GUM
- Correlation: Pearson, Spearman, Kendall, and cross-correlation with time lag
- Vibration: ISO 10816/20816, integration from acceleration to velocity to displacement, envelope
  analysis with bearing fault frequencies, order analysis using a tachometer signal, ISO 2631-1, and DIN EN 60068
- Electrical: true RMS, harmonics and THD, active, reactive, and apparent power,
  cos φ, ripple, and inrush current
- Mechanical: rainflow counting (ASTM E1049) with an S–N curve and cumulative damage by Miner's rule,
  threshold events, rotational speed from tachometer pulses, step response, and a formula-based channel calculator

The application identifies the measured quantity from its unit (acceleration, velocity, displacement,
voltage, current, power, temperature, force, pressure, strain, or rotational speed). Each analysis
then uses the appropriate units.

**Reports**
- PDF, Word (.docx), PowerPoint (.pptx), Excel (.xlsx with charts), and plain text
- Includes a cover page, table of contents, tables, and charts
- Microsoft Office is not required

## Sample Report
<img width="900" height="1273" alt="Sample report" src="https://github.com/user-attachments/assets/71c8024e-73ea-4cce-9330-9549fdcdbdc1" />

## Suite
<img width="1480" height="940" alt="Didi's Scientific IMC Suite screenshot" src="https://github.com/user-attachments/assets/ad2151ba-734b-4c13-8c0c-97e99de88dcc" />

## Demo Downloads

- [PDF](https://github.com/user-attachments/files/35957928/Demo_Bericht.pdf)
- [Word](https://github.com/user-attachments/files/35957927/Demo_Bericht.docx)
- [PowerPoint](https://github.com/user-attachments/files/35957922/Demo_Bericht.pptx)
- [Excel report](https://github.com/user-attachments/files/35957924/Demo_Bericht.xlsx)
- [Excel measurement data](https://github.com/user-attachments/files/35957926/Demo_Messdaten.xlsx)
- [Text](https://github.com/user-attachments/files/35957923/Demo_Bericht.txt)

## Installers

[Download the Linux x64 package 0.7.1 (.deb)](https://github.com/Djelli96/Didis-Scientific-IMC-Suite/releases/download/v0.7.1/didis-scientific-imc-suite_0.7.1_amd64.deb)

Build the Linux package with `bash installer/build-linux.sh`. Package dependencies declare the required runtime libraries and minimum GLIBC version.

## Windows Installer

[Download the Windows x64 installer 0.7.1 (.msi)](https://github.com/Djelli96/Didis-Scientific-IMC-Suite/releases/download/v0.7.1/Didi-Scientific-IMC-Suite-Setup-0.7.1-x64.msi)
Rust is not required to install the application.

To build the installer yourself (Windows, Rust MSVC toolchain, and WiX 6):

```powershell
powershell -NoProfile -File installer/build.ps1
```

The MSI file is written to `target/installer`.

## Getting Started

Prerequisite for building from source: [Rust](https://rustup.rs) (stable).

```sh
cargo run --release                                   # Launch the GUI
cargo run --release --bin imc-info -- messung.raw       # Inspect a RAW file
cargo run --release --example demo_report -- ausgabe   # Generate a sample report in all formats
cargo test --lib                                       # Run the tests
```

In the GUI, select “🧪 Sample file” to generate an imc RAW demo measurement
with rolling-element bearing, mains, strain-gauge, and temperature data. You can use it to try every tab.

Use the language menu in the toolbar to switch between German and English.
Set `SUITE_LANGUAGE=en` to start the interface in English. New results use the selected language;
existing results and imported channel names are unchanged.

On Windows, the GUI uses OpenGL by default. If your graphics driver has trouble with OpenGL,
set the environment variable `SUITE_RENDERER=wgpu` to launch the application with Wgpu instead.

## Project Structure

| Directory | Contents |
|---|---|
| `src/io` | Import: imc RAW parser, CSV/TXT, Excel |
| `src/data` | Data model (channels, time axis in seconds, units) |
| `src/dsp` | Signal processing: FFT, filters, window functions, Welch, STFT, CWT, Hilbert transform, integration |
| `src/analysis` | Domain-specific analyses (one module per topic) |
| `src/report` | Report model, charts, and PDF/DOCX/PPTX/XLSX export |
| `src/gui` | egui interface with tabs and background jobs |

## License

Apache License 2.0 — see [LICENSE](LICENSE).

## Notice

This is not an official product of imc Test & Measurement GmbH. imc, imc FAMOS, and imc STUDIO
are trademarks of their respective owners.
