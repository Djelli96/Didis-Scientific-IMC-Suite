# Didi's Scientific IMC Suite

**Messdaten öffnen, Stromspitzen untersuchen, Kennlinien bilden und Prüfberichte erstellen — als native Rust-Desktopanwendung.**

Die Suite liest Messdateien aus imc-Systemen sowie Tabellen und offene Austauschformate.
Skalierung, Zeitachsen, Kanaltrigger und Metadaten bleiben bei der Auswertung berücksichtigt.
Die Oberfläche ist auf drei Arbeitsbereiche reduziert: **Messdaten**, **Auswertung** und **Bericht**.
Deutsch und Englisch lassen sich im Programm umschalten.

## Installation — Version 0.7.1

**Windows: Installer-Revision r2** korrigiert den Paketkopf des ursprünglichen
MSI, das Windows 11 beim Öffnen abweisen konnte. Bitte die Datei mit `-r2.msi`
neu herunterladen. Die Anwendungsversion bleibt 0.7.1.

| System | Download | Installation |
|---|---|---|
| Windows x64 | [Windows-Installer (.msi)](https://github.com/Djelli96/Didis-Scientific-IMC-Suite/releases/download/v0.7.1/Didi-Scientific-IMC-Suite-Setup-0.7.1-x64-r2.msi) | MSI öffnen und installieren; Startmenüeintrag wird angelegt. |
| Linux amd64, GLIBC ≥ 2.39 | [Debian-Paket (.deb)](https://github.com/Djelli96/Didis-Scientific-IMC-Suite/releases/download/v0.7.1/didis-scientific-imc-suite_0.7.1_amd64.deb) | Im Downloadverzeichnis den unten stehenden Befehl ausführen. |

```bash
sudo apt install ./didis-scientific-imc-suite_0.7.1_amd64.deb
```

Die fertige Anwendung benötigt weder eine Rust- noch eine Python-Installation.
HDF5 ist in den Programmen eingebunden. Das Linux-Paket nennt seine benötigten
Systembibliotheken und GLIBC ab Version **2.39** in den Paketabhängigkeiten;
es ist dadurch nicht für jede ältere Linux-Distribution geeignet.

[Alle Veröffentlichungen und Prüfsummen](https://github.com/Djelli96/Didis-Scientific-IMC-Suite/releases)

## Messdaten im Mittelpunkt

Dateien per **Öffnen** oder Drag-and-drop laden, einen Kanal in der Seitenleiste
auswählen und die gewünschten Kurven mit den Kontrollkästchen einblenden.
Eine integrierte Beispielmessung ist über das Dateimenü verfügbar.

Die an FAMOS angelehnte Darstellung verwendet helle Diagrammflächen, ein feines
Raster und farbige Messkurven. Kurven gleicher Einheit lassen sich überlagern.
Zusammengehörige Zeitachsen sind gekoppelt; Mausrad, Verschieben und Bereichszoom
ermöglichen die Untersuchung einzelner Ereignisse. **Messcursor A/B** rasten an
Originalsamples ein und zeigen Werte sowie Differenzen an.

![Messdatenansicht mit Kanalwahl und Kurven](docs/screenshots/01_daten.png)

## Schnelle Stromstöße und Peak-Werte

Der Schalter **Peak** beschriftet die gemessene Spitze direkt an der Kurve —
wahlweise für den gesamten Kanal oder den sichtbaren Ausschnitt. Die Suche läuft
über die Originalsamples vor der Datenreduktion für die Anzeige. Auch negative
Stromstöße und Spitzen am Rand werden berücksichtigt.

Unter **Auswertung → Strom & Spannung** bietet die Stromstoßauswertung:

- Auswahl von Polarität, Grundwert, Zeitfenster und Breitenpegel;
- gemessenen Peak mit Zeitpunkt und Sampleindex;
- interpolierte Pulsbreite zwischen den Flanken;
- Ladung und I²t innerhalb des ermittelten Breitenintervalls, bei Stromkanälen in Ampere umgerechnet.

Fehlende Flanken, Messlücken oder Segmentgrenzen ergeben keine erfundene vollständige
Pulsbreite. Ein analoger Spitzenwert zwischen zwei Abtastpunkten ist aus einer
Datei nicht rekonstruierbar.

![Beispiel eines synthetischen 100-kHz-Stromstoßes](docs/screenshots/07_stromstoss.png)

## Powercurve / XY-Kennlinien

Der Hauptkanal bildet Y, der Zweitkanal X: beispielsweise Leistung über Drehzahl
oder Windgeschwindigkeit. Die Ansicht zeigt die Messpunktwolke, Klassenmittel,
Minimum und Maximum; die Tabelle ergänzt Standardabweichung und Punktanzahl.
Die Klassenstatistik verwendet alle gültigen zugeordneten Messpunkte.

Identische Zeitraster bleiben unverändert. Unterschiedliche Raster werden im
gemeinsamen Zeitbereich unter Berücksichtigung der Triggerzeiten ausgerichtet.
Die Funktion bildet allgemeine Messkennlinien und ersetzt keine Zertifizierung
einer Windenergieanlage.

![XY-Kennlinie mit Messpunkten und Klassenstatistik](docs/screenshots/08_powercurve.png)

## Unterstützte Datenformate

| Format | Lesen | Schreiben | Umfang |
|---|---|---|---|
| IMC2 / FAMOS RAW, DAT | ja | ja | Skalierung, Codepages, Ringpuffer, Mehrkanalfelder, gemeinsame X-Achsen, XY, komplexe Komponenten, Gruppen, Texte, Einzelwerte und Kanaltrigger |
| IMC3 RAW, DAT | begrenzt | nein | Unkomprimierte RN1-Bündel mit mehreren Kanälen und explizitem XY, indexierte RC5-Messungen und das bisherige Einkanal-Layout |
| CSV, TSV, TXT, ASC | ja | CSV/TSV/TXT | Konfigurierbare Zeitspalte/-einheit beim Import; getrennte X/Y-Spalten je Kanal beim Export |
| XLSX, XLSM, XLS, XLSB, ODS | ja | XLSX | Tabellenimport und Messdatenexport ohne Office-Laufzeit |
| JSON | ja | ja | Suite-Schema einschließlich Metadaten und exakter 64-Bit-Rohwerte |
| HDF5 | ja | ja | Komprimiertes Suite-Schema, Hartwich-Konverterlayout und definierte Kanalgruppen |
| Parquet | ja | ja | Komprimiertes Suite-Schema sowie Import flacher numerischer Tabellen |
| PDF, DOCX, PPTX | nein | ja | Analyseberichte mit Diagrammen und Tabellen |

**Grenzen werden ausdrücklich angezeigt.** Unbekannte IMC3-Layouts, beliebige
HDF5-Hierarchien und unbekannte Binärformate werden nicht als Messwerte geraten.
IMC2-Typen 9/10 und vollständige BUS-/CAN-Ereignisdekodierung sind nicht implementiert.
Physikalische Berechnungen verwenden `f64`; exakte 64-Bit-ADC-Werte werden separat erhalten.

Die vollständigen Layouts, Exportgrenzen und Zeitachsenregeln stehen in
[Datenformate und Funktionsgrenzen](docs/FORMAT_SUPPORT.md).
Die ausgeführten Gegenprüfungen sind im [Prüfnachweis für 0.7.1](docs/VALIDATION_0.7.1.md) beschrieben.

## Weitere Auswertungen und Berichte

- **Zeit und Statistik:** Kennwerte, Histogramme, Peaks, Trends, Hüllkurve und Autokorrelation.
- **Frequenz:** FFT, Welch-PSD, Oktav-/Terzbänder, Spektrogramm, STFT, Wavelet und Wasserfall.
- **Signalaufbereitung:** Filter als neue Kanäle, Datenqualität, Ausreißer und Messunsicherheit.
- **Korrelation:** Pearson, Spearman, Kendall und Kreuzkorrelation mit Zeitversatz.
- **Schwingung:** Integration, Hüllkurvenspektrum mit Lagerfrequenzen, Tacho-/Ordnungsanalyse sowie vorhandene ISO-/DIN-Auswerteverfahren.
- **Elektrik:** RMS, Harmonische, THD, Wirk-/Blind-/Scheinleistung, Leistungsfaktor, Welligkeit und Einschaltstrom.
- **Mechanik:** Rainflow, Wöhlerlinie/Miner-Schaden, Schwellwertereignisse, Drehzahl, Sprungantwort und Kanalrechner.

Gleichmäßig abtastende DSP-Verfahren prüfen das Zeitraster. Zusammenhängende
Aufnahmesegmente lassen sich als einzelne Kanäle übernehmen. Eine manuelle
Abtastrate ist eine ausdrückliche Interpretation der Daten und füllt keine Messlücken.

Analyseergebnisse lassen sich im Bereich **Bericht** sammeln und als PDF, Word,
PowerPoint, Excel oder Text ausgeben. Messdaten werden separat exportiert.

## Stapelkonvertierung und Diagnose

Die Installer enthalten `imc_convert` und `imc-info` zusätzlich zur Oberfläche.
Unter Linux sind auch `imc-convert` und `scientific-suite` als Aufrufnamen vorhanden.
Unter Windows liegen die Werkzeuge in `%LOCALAPPDATA%\Didi's Scientific IMC Suite`;
sie werden mit ihrem vollständigen Pfad oder aus diesem Ordner aufgerufen.

```bash
imc_convert messungen/ --recursive --pattern '*.raw' --format h5 --output ausgabe/
imc_convert a.raw b.dat --combine --format parquet --output ausgabe/
imc_convert messung.raw --per-channel --delimiter ';' --format csv --output ausgabe/
imc_convert messung.raw --absolute-time --format csv --output ausgabe/
imc_convert messung.raw --list
imc_convert messungen/ --recursive --pattern '*.raw' --check --status-json
imc-info messung.raw --keys --values 10 --json --strict
```

Vorhandene Ausgaben benötigen `--overwrite`; Quelldateien sind als Ausgabe geschützt.
Textdateien verwenden einen Dezimalpunkt. `imc-info` diagnostiziert IMC2 und IMC3.
`--check` prüft den Import und das Messdatenmodell, erzeugt aber keine Messdateien.
`--status-json` protokolliert Importe und Ausgaben einschließlich Teilerfolgen.
Für die bestehende optionale Python-Schnittstelle derselben Rust-Funktionen
siehe [Python-Bindings](bindings/python/README.md).

## imc STUDIO – Prüfstand-Prototyp

Unter Windows kann die Suite über **Datei → imc STUDIO-Experiment starten …**
ein vorbereitetes Experiment öffnen oder explizit dessen Messung oder
Sequencer starten. Das setzt eine vorhandene STUDIO-Installation und ein
eingerichtetes Experiment voraus.
Messstart und Sequencer-Start sind erst nach einer Bestätigung möglich.
Als Experiment lässt sich auch ein Verweis im Format
`imcDB://Datenbank\Projekt\Experiment` angeben. STUDIO muss dazu das passende
Datenbankverzeichnis verwenden; die Suite öffnet keine Datenbank selbst.
Der Launcher verwendet die [dokumentierte STUDIO-Kommandozeile](https://www.imc-tm.de/fileadmin/Public/Downloads/Manuals/imc_STUDIO/imc_STUDIO_2025-Handbuch.pdf#page=35).
Er startet eine neue STUDIO-Instanz; ein gestarteter Prozess bestätigt nicht,
dass die Messung läuft.

```powershell
cargo run --locked --bin imc_studio -- launch --studio 'C:\Pfad\imc.Studio.exe' --experiment 'C:\Pruefstand\Versuch.imcstudio' --action sequence --dry-run
cargo run --locked --bin imc_studio -- launch --studio 'C:\Pfad\imc.Studio.exe' --experiment 'imcDB://DB\StandardProject\MyExperiment' --dry-run
cargo run --locked --bin imc_studio -- demo --chunk-size 3
cargo run --locked --bin imc_studio -- replay messung.raw --channel 'Strom L1'
```

`--dry-run` zeigt den Startbefehl an, ohne einen Prozess zu starten. `demo` und
`replay` geben synthetische bzw. bereits aufgezeichnete Messwerte als NDJSON
aus. Sie sind keine Live-Hardwareverbindung. Der Prototyp enthält weder eine
Anbindung an eine laufende STUDIO-Sitzung noch eine Stopp- oder Echtzeitsteuerung.

Unter **Datei → Lokale Messdatenvorschau …** kann die Suite einen
lokalen NDJSON-Messdatenstream anzeigen. Zum Testen den Empfänger starten und
danach z. B. `cargo run --locked --bin imc_studio -- demo --connect 47821`
ausführen. Der [Vorschaudatenstrom](docs/LOCAL_MEASUREMENT_PREVIEW.md)
ist rein lesend; für Live-Gerätedaten muss ein Herstelleradapter die Werte liefern.

## Große und segmentierte Messungen

Über **Datei → IMC3 selektiv öffnen …** liest die Suite den Kanalindex einer
strukturierten IMC3-Datei, ohne Messwerte zu dekodieren. Anschließend lassen
sich einzelne Kanäle und bei Zeitkanälen ein Zeitfenster auswählen.
**Messdaten → Trigger und Aufnahmequalität** zeigt Datei- und Kanaltrigger,
Segmentgrenzen, belegte Lücken und ungültige Samples getrennt an.

```bash
imc-info versuch.raw --preview --json
imc_convert versuch.raw --channel 'Strom L1' --time-window 0 0.01 --format parquet
imc-info versuch.raw --quality --json
```

Unter **Frequenz → Zwei Kanäle** ergänzt der H1-Frequenzgang die Einzelkanal-FFT
um Betrag, Phase, Kreuzleistungsdichte und Kohärenz. Primärkanal = Eingang,
Zweitkanal = Ausgang. Die Analyse verwendet ein gemeinsames aufgezeichnetes
Zeitraster und interpoliert nicht.

## Zeitraster, Ordnungen und Lastkollektive

- **Filter & Qualität → Zeitgitter:** Der Hauptkanal bleibt unverändert. Ein
  neuer Kanal erhält entweder eine gewählte Zielrate oder das Zeitraster des
  Zweitkanals im gemeinsamen Zeitbereich. Sind zwei Kanaltrigger vorhanden,
  geht ihr Versatz ein; ohne Trigger wird der gemeinsame relative Zeitbezug
  ausdrücklich als Annahme dokumentiert. Fehlende Werte und dokumentierte
  Segmentgrenzen werden nicht überbrückt. Ein optionaler maximaler
  Stützstellenabstand trennt weitere Blöcke.
- **Heruntertakten:** Regelmäßige Eingangspunkte werden pro Aufnahmeblock
  mit einem nullphasigen Butterworth-Tiefpass vorgefiltert
  (Grenzfrequenz = 40 % der Zielrate). Zu kurze Filterblöcke bleiben fehlend.
  Nicht äquidistante Blöcke werden nicht mit einem äquidistanten Filter
  heruntergetaktet. Der abgeleitete Kanal speichert Einstellungen und
  Herkunft; für gleichmäßig abtastende Analysen getrennte Segmente einzeln wählen.
- **Schwingung → Ordnungsanalyse mit Tacho:** Die Winkelabtastung nutzt
  beim Heruntertakten eine konservative Anti-Aliasing-Grenze. Der Bericht
  zeigt, ob die nutzbare Ordnung begrenzt wurde. Bei ausreichend langer
  Drehzahländerung zeigt die Ordnungskarte Amplituden nach Drehzahlklasse.
- **Mechanik & Ereignisse → Rainflow-Matrix:** Klassiert Lastwechsel nach
  Amplitude und Mittelwert. Ein Hysteresewert kann kleine Umkehrungen
  unterdrücken. Für Laufvergleiche dieselben festen Klassen verwenden;
  Zyklen außerhalb des Rasters werden separat gezählt. Die klassische
  Rainflow-/Miner-Auswertung bleibt verfügbar.

## Prüfprofile und automatische Bewertung

Über **Datei → Prüfprofile** lassen sich versionierte JSON-Profile mit mehreren
Kanälen anlegen, bearbeiten und auf die abgeschlossene Aufnahme anwenden.
Die Auswertung zeigt das Gesamtergebnis und die einzelnen Grenzwerte; PDF und
JSON lassen sich separat exportieren. Bei einer Prüfung aus der Kommandozeile:

```powershell
cargo run --locked --bin imc_test -- versuch.raw --profile examples/acceptance-profile.json --pdf pruefbericht.pdf > ergebnis.json
```

Das [Beispielprofil](examples/acceptance-profile.json) verwendet beispielhafte
Grenzwerte. Kanalnamen, Einheiten, Fenster und Grenzen müssen zum Prüfverfahren
passen. Bei der [STUDIO-Dateiübergabe](docs/STUDIO_TEST_HANDOFF.md) bleibt
STUDIO für die Aufnahme verantwortlich; die Rust-Auswertung verarbeitet den
abgeschlossenen Lauf und gibt das Ergebnis als PDF und JSON aus.

### Einzelnen Puls ohne Profil bewerten

`imc_test` prüft einen aufgezeichneten Kanal gegen vorgegebene Pulsgrenzwerte
und gibt Messwert, Grenzwerte und Ergebnis als JSON aus:

```powershell
cargo run --locked --bin imc_test -- versuch.raw --channel 'Strom L1' --expect-unit A --peak-min 10 --peak-max 30 --width-max 0.0005 > ergebnis.json
```

Peak-Grenzen beziehen sich auf den Betrag der Auslenkung vom Grundwert;
der vorzeichenbehaftete Originalmesswert bleibt im Bericht. Pulsbreiten
werden in Sekunden geprüft, standardmäßig bei 50 % der Auslenkung.
Exitcodes: `0` bestanden, `1` nicht bestanden, `2` nicht entscheidbar
(z. B. fehlende Flanken oder Importwarnung), `3` Aufruf-/Ausgabefehler.
Importwarnungen müssen bewusst mit `--allow-import-warnings` zugelassen
werden und bleiben auch dann im Bericht. Kein aktiver Hardwaretest wird gestartet.

### Prüfläufe mit einer Referenz vergleichen

```powershell
cargo run --locked --bin imc_compare_runs -- referenz.json lauf-02.json lauf-03.json > vergleich.json
```

Der Vergleich verlangt dasselbe vollständige Prüfprofil und dieselben
Kriterien und Einheiten. Er gibt je Kriterium die Abweichung zur Referenz
aus sowie Anzahl, Minimum, Maximum und Mittelwert über die vergleichbaren
Läufe. Fehlende oder nicht entscheidbare Werte werden ausgewiesen, nicht als
Null gewertet. Die ursprünglichen Prüfurteile bleiben unverändert;
Exitcode `0` bedeutet hier nur, dass der Vergleich erstellt werden konnte.

## Aus dem Quellcode bauen

Benötigt werden Rust, ein C/C++-Compiler und CMake sowie die Systembibliotheken für
Fenster, Schrift und Grafik. Die Versionsauflösung ist in `Cargo.lock` festgehalten.

```bash
cargo build --locked --release --bins
cargo test --locked --release --all-targets
cargo run --release --bin scientific_suite
```

Linux-Paket bauen:

```bash
bash installer/build-linux.sh
```

Windows-MSI unter Windows mit MSVC-Buildtools, CMake, Python 3 und WiX 6 bauen:

```powershell
powershell -NoProfile -File installer/build.ps1
```

Für einen Windows-Crossbuild unter Linux gibt es zusätzlich
[installer/build-windows.sh](installer/build-windows.sh). Dafür werden cargo-xwin,
Clang/LLVM, CMake, Ninja, Wine, Python 3 und wixl benötigt. Die Pakete landen in `target/installer`.
Mit `SUITE_RENDERER=wgpu` lässt sich alternativ zum standardmäßigen OpenGL-Renderer
der WGPU-Renderer auswählen.

## Herkunft und Lizenz

Die Suite steht unter [Apache-2.0](LICENSE). Funktionale Referenzen für die
eigenständigen Rust-Erweiterungen waren [IMCtermite](https://github.com/RecordEvolution/IMCtermite),
[ImcFamosFile](https://github.com/Apollo3zehn/ImcFamosFile) und
[FamosIMC3-Converter](https://github.com/Hartwich/FamosIMC3-Converter).
Die Anwendung benötigt keines dieser Programme zur Laufzeit.

[Drittanbieterhinweise](THIRD_PARTY_NOTICES.md) erläutern die Abgrenzung und
Abhängigkeiten. Die Installer enthalten die zugehörigen Lizenztexte.

---

## English

Didi's Scientific IMC Suite is a native Rust desktop application for measurement
analysis, transient current peaks, XY characteristic curves and test reports.
Its simplified interface offers **Measurements**, **Analysis** and **Report**;
the application language can be switched between German and English.

Download the [Windows x64 MSI](https://github.com/Djelli96/Didis-Scientific-IMC-Suite/releases/download/v0.7.1/Didi-Scientific-IMC-Suite-Setup-0.7.1-x64-r2.msi)
or [Linux amd64 DEB](https://github.com/Djelli96/Didis-Scientific-IMC-Suite/releases/download/v0.7.1/didis-scientific-imc-suite_0.7.1_amd64.deb).
The installed application needs neither Rust nor Python. The Linux package requires
GLIBC **2.39 or newer**; its system requirements are encoded in the package dependencies.

Version 0.7.1 adds original-sample peak labels and A/B cursors, pulse width, charge
and I²t, XY power curves, extended IMC2 support, verified IMC3 layouts, JSON/HDF5/
Parquet interchange, FAMOS RAW export and batch conversion. Existing analyses and
PDF/DOCX/PPTX/XLSX reports remain available. Unknown binary layouts are rejected;
support is limited to the layouts documented in [FORMAT_SUPPORT.md](docs/FORMAT_SUPPORT.md).

Use the build and conversion commands above. See the [optional Python bindings](bindings/python/README.md)
for scripted access to the same Rust importers and exporters.





## Further Notice

The Code is free for anyone to use for private or commercial purposes.



