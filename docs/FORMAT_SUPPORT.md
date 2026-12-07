# Datenformate und neue Funktionen ab 0.7.1

Die Parser sind eigenständige Rust-Implementierungen. Als funktionale Referenzen
wurden IMCtermite, ImcFamosFile und FamosIMC3-Converter verwendet. Die folgende
Tabelle beschreibt die implementierte Unterstützung, nicht sämtliche denkbaren
Varianten eines Herstellerformats.

| Format | Import | Export | Umfang und Grenzen |
|---|---|---|---|
| IMC2/FAMOS RAW/DAT | ja | ja | Integer 8/16/32/48/64 Bit, float32/64, digitale 16-Bit-Wörter, Bitkanäle, Little-/Big-Endian beim Lesen; Skalierung, Codepage, Ringpuffer, verschachtelte Daten, Mehrkanalfelder, gemeinsame X-Achsen und XY; komplexe Felder 4/5/6 mit zweiter Komponente; Gruppen, Texte, Einzelwerte und Kanaltrigger |
| IMC3 RAW/DAT | begrenzt | nein | Verifiziertes Layout `|imc3,1;`, ein Kanal, CM1-Typ 7 (Little-Endian float32), RC5 mit expliziter Nutzdatenlänge oder abschließender RN1-Block; X/Y/Z-Metadaten und Skalierung. Unbekannte Typen, mehrdeutige Blöcke und Mehrkanaldateien werden abgewiesen. |
| CSV/TSV/TXT/ASC | ja | CSV/TSV/TXT | Wählbare Zeitspalte/-einheit beim Import; getrennte X/Y-Spalten je Kanal beim Export; frei wählbares Trennzeichen, korrektes Quoting, optionale absolute UTC-Zeitstempel. Zahlenexport mit Dezimalpunkt. |
| Excel XLSX/XLSM/XLS/XLSB, ODS | ja | XLSX | Bestehender Tabellenimport; beim Export Messdaten oder Berichte, ohne Office-Laufzeit |
| JSON | ja | ja | Suite-Datensatzschema mit Metadaten, komplexer zweiter Komponente und exakten 64-Bit-ADC-Werten. NaN als `null`, ±Unendlich als explizite Zeichenfolge. Metadatenliste ohne Messwerte über CLI. |
| HDF5 | ja | ja | Komprimiertes Suite-Schema, Hartwich-Konverterlayout und klar definierte `/channels/name/value`-Gruppen; beliebige HDF5-Hierarchien und multidimensionale Arrays werden nicht als Messkanäle geraten. |
| Parquet | ja | ja | Komprimiertes Suite-Schema mit Metadaten und typisierten 64-Bit-Werten; zusätzlich flache numerische Tabellen. Fehlende/mehrdeutige Zeitinformation erzeugt keine erfundene Abtastrate. |
| PDF/DOCX/PPTX | nein | ja | Analyseberichte mit denselben Diagrammen, Tabellen und Beschriftungen |

## Bewusste Grenzen

- IMC2-Datentypen 9 (Transitional Recording) und 10 (ASCII-Timestamps) sind mangels
  verifiziertem Binärlayout nicht implementiert. Die drei Referenzen bieten dafür
  ebenfalls keine allgemein verwendbare Dekodierung.
- BUS-Extraktionsregeln und proprietäre Ereignisreferenzen werden als Zusatzdaten
  erhalten und mit Hinweis versehen; es erfolgt keine vollständige BUS-/CAN-Dekodierung.
- Puffersegmente einschließlich Zeitlücken werden erhalten. CZ-/Ereignismetadaten
  stellen noch keine vollständige dreidimensionale oder ereignisbasierte Auswertung dar.
  Unter **Messdaten → Metadaten und Importhinweise → Aufnahmesegmente als einzelne Kanäle anzeigen** lassen sich
  zusammenhängende Segmente als eigene Kanäle übernehmen. FFT, Filter und andere
  gleichmäßig abtastende DSP-Verfahren weisen ungleichmäßige Zeitraster und
  Segmentlücken ab. Eine ausdrücklich gesetzte manuelle Abtastrate überschreibt
  diese Prüfung; sie rekonstruiert keine fehlenden Messwerte.
- 64-Bit-Rohwerte bleiben exakt in den Metadaten und binären Exporten erhalten.
  Physikalische Berechnungen verwenden `f64`; oberhalb 2^53 sind nicht mehr alle
  Ganzzahlen darin exakt darstellbar. Der Import weist darauf hin.
- RAW-Export stellt physikalische Werte als float64 dar; konsistente exakte
  64-Bit-Rohwerte behalten die Kalibrierung. Nicht darstellbare Kombinationen werden
  abgewiesen. JSON/HDF5/Parquet eignen sich zum vollständigen Suite-Austausch.

## Stromstoß und Peak

Unter **Messdaten** wird der gemessene Peak direkt an der Kurve beschriftet,
wahlweise nur im sichtbaren Ausschnitt. Die Auswahl erfolgt aus Originalsamples,
vor der Min-/Max-Reduktion für die Anzeige. Negative Stromstöße und Randpunkte
werden berücksichtigt. Messcursor A/B rasten ebenfalls an Originalsamples ein.

Unter **Auswertung → Strom & Spannung** bietet **Peak im Diagramm** zusätzlich
Zeitfenster, Polarität, Grundwert und Breitenpegel. Die Pulsbreite wird durch
lineare Interpolation der Flanken bestimmt; Ladung und I²t gelten nur für das
angezeigte Breitenintervall und werden auf Ampere umgerechnet. Fehlende Flanken,
Messlücken und Segmentgrenzen liefern keine erfundene vollständige Pulsbreite.
Der analoge Spitzenwert zwischen zwei Abtastpunkten ist nicht rekonstruierbar.

## Powercurve

**Auswertung → Strom & Spannung → Powercurve / XY** stellt den Hauptkanal als Y
über dem Zweitkanal X dar, zum Beispiel Leistung über Drehzahl oder
Windgeschwindigkeit. Messpunkte, Klassenmittel, Minimum und Maximum sind sichtbar.
Alle gültigen zugeordneten Messpunkte gehen in die Klassenstatistik ein. Bei
unterschiedlichen Zeitrastern wird über den gemeinsamen Bereich interpoliert.
Eine Leistungskennlinie ist keine automatische Windturbinen-Zertifizierung.

## Stapelkonvertierung

```sh
imc_convert messungen/ --recursive --pattern '*.raw' --format h5 --output ausgabe/
imc_convert a.raw b.dat --combine --format parquet --output ausgabe/
imc_convert messung.raw --per-channel --delimiter ';' --format csv --output ausgabe/
imc_convert messung.raw --absolute-time --format csv --output ausgabe/
imc_convert messung.raw --list
```

Vorhandene Ausgaben werden nur mit `--overwrite` ersetzt. Quelldateien dürfen nie
als Ziel verwendet werden. Unter Linux installiert das Paket zusätzlich den
Aufrufnamen `imc-convert`.
