[Demo_Bericht.pptx](https://github.com/user-attachments/files/35957922/Demo_Bericht.pptx)# Didi's Scientific IMC Suite

Desktop-Anwendung zur Auswertung von Messdaten aus imc-Messsystemen, geschrieben in Rust.
Sie liest imc-RAW-Dateien direkt, rechnet sie in physikalische Werte mit richtiger Zeitachse um
und erstellt fertige Prüfberichte.

## Warum?

Bei imc-RAW-Dateien entscheiden zwei Angaben darüber, ob die Ergebnisse stimmen: die Skalierung
der Rohwerte (`phys = roh × Faktor + Offset`) und die Zeiteinheit des Abtastintervalls
(s, ms, µs …). Werden sie ignoriert, stimmen Amplituden und Abtastraten nicht und damit auch
kein Spektrum. Die Suite liest beides aus der Datei und rechnet einheitlich in SI-Einheiten.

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
  
#Beispielbericht
<img width="900" height="1273" alt="Beispielbericht" src="https://github.com/user-attachments/assets/71c8024e-73ea-4cce-9330-9549fdcdbdc1" />

#Suite
<img width="1480" height="940" alt="Didis Suite 1" src="https://github.com/user-attachments/assets/ad2151ba-734b-4c13-8c0c-97e99de88dcc" />

#Demo Reports 
[Up[Demo_Bericht.txt](https://github.com/user-attachments/files/35957923/Demo_Bericht.txt)[Demo_Bericht.pdf](https://github.com/user-attachments/files/35957928/Demo_Bericht.pdf)
[Demo_Bericht.docx](https://github.com/user-attachments/files/35957927/Demo_Bericht.docx)
[Demo_Messdaten.xlsx](https://github.com/user-attachments/files/35957926/Demo_Messdaten.xlsx)
[Demo_Bericht.xlsx](https://github.com/user-attachments/files/35957924/Demo_Bericht.xlsx)
loading Demo_Bericht.pptx…]()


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
