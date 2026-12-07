# Prüfung der Version 0.7.1

Geprüft am 7. Dezember 2026. Die Angaben beziehen sich auf die dokumentierten
Layouts; sie sind keine Zusage für unbekannte Varianten des Herstellerformats.

## Automatisierte und unabhängige Datenprüfungen

- 123 Rust-Bibliothekstests bestanden, darunter Originalsample-Peaks,
  Pulsbreiten und I²t, negative Impulse, Grundwert, Segmentgrenzen,
  ungleichmäßige Zeitachsen, UTC-Triggerausrichtung und Metadaten abgeleiteter Kanäle.
- Neun Export-/CLI-Integrationstests und zwei CLI-Optionstests bestanden:
  CSV-Quoting, Mikrosekunden-Zeitstempel, JSON, RAW, exakte Integerwerte,
  komplexe Komponenten, Gruppen sowie Schutz vorhandener Dateien und Quellen.
- Zehn IMC3-/HDF5-Integrationstests bestanden, einschließlich expliziter
  Nutzdatenlängen, Markerbytes innerhalb von Samples, abgewiesener unbekannter
  Layouts, Kompression, NaN/Inf, komplexer Komponenten und exakter 64-Bit-Werte.
- 95 öffentliche IMC2-Referenzdateien mit dem Rust-Parser eingelesen.
  Davon ist eine Datei absichtlich beschädigt und liefert ausdrückliche
  Kürzungswarnungen; dies wurde nicht als fehlerfreie Messung bewertet.
- Gegenprüfung eines XY-Datensatzes mit dem separat kompilierten ursprünglichen
  IMCtermite-C++-Konverter: 13.094 Y-Samples identisch; maximale X-Abweichung
  etwa 5,68 × 10⁻¹⁴.
- Unabhängiger RAW-Rücklesetest mit dem C#-Reader von ImcFamosFile:
  Unicode-Kanalnamen, Gruppen, Texte, Einzelwerte, explizite X-Werte und komplexe
  Komponenten eines Mehrkanaldatensatzes korrekt. Es waren keine manuellen
  Änderungen an der erzeugten RAW-Datei erforderlich.
- Produktions-CLI: JSON, CSV, TSV, HDF5, Parquet, RAW und XLSX aus einer realen
  Referenzdatei mit 2.402 Samples erzeugt. Nach erneutem Einlesen von HDF5,
  Parquet und RAW stimmen Kanalname, Einheit, Messwerte und Zeitachse überein.
- Ein weiterer Parquet-Rücklesetest mit mehreren Kanälen bestätigt auch
  Gruppen-/Text-/Einzelwert-Metadaten und komplexe Komponenten.

## Verwendete Referenzstände

| Projekt | Commit |
|---|---|
| [RecordEvolution/IMCtermite](https://github.com/RecordEvolution/IMCtermite) | `2eec5fae8e6a9389d2e466d3303b8f4a56d0ade2` |
| [Apollo3zehn/ImcFamosFile](https://github.com/Apollo3zehn/ImcFamosFile) | `ab38582da7f03ca648af051f5cc3d87caaa085f9` |
| [Hartwich/FamosIMC3-Converter](https://github.com/Hartwich/FamosIMC3-Converter) | `1d999b6c76ad32b86b7cd9fbd5a873a0e940bfa1` |

Funktionaler Abgleich bedeutet keine Übernahme sämtlicher Implementierungen.
Die Herkunfts- und Lizenzhinweise stehen in [THIRD_PARTY_NOTICES.md](../THIRD_PARTY_NOTICES.md),
die verbleibenden Grenzen in [FORMAT_SUPPORT.md](FORMAT_SUPPORT.md).
