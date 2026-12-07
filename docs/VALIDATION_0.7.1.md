# Prüfung der Version 0.7.1

Geprüft am 7. Dezember 2026. Die Angaben beziehen sich auf die dokumentierten
Layouts; sie sind keine Zusage für unbekannte Varianten des Herstellerformats.

## Build und Oberfläche

- Rust 1.100.1, Linux x86_64; `cargo test --locked --release --all-targets`:
  insgesamt **150 Tests bestanden**, keine fehlgeschlagenen Tests.
- Windows x64/MSVC: Release-Build aller drei Programme mit statischer C-Laufzeit
  und statisch eingebundenem HDF5 erfolgreich. Die fehlenden Debug-PDB-Dateien
  des Microsoft-CRT erzeugen Linkerwarnungen, keine fehlenden Laufzeitbibliotheken.
- Native Linux-Oberfläche unter Xvfb/Software-OpenGL gestartet und alle acht
  Demoansichten erfolgreich erzeugt.
- Windows-Oberfläche unter Wine/Xvfb gestartet und acht Demoansichten erfolgreich
  erzeugt, einschließlich des synthetischen 100-kHz-Stromstoßes und der XY-Kennlinie.
  Die drei README-Abbildungen stammen aus diesem Lauf.
- Windows-Konverter unter Wine: reale XY-RAW-Datei über HDF5 nach JSON
  konvertiert; 13.094 Samples erhalten.
- Optionale Python-Erweiterung als natives Release-Modul gebaut und einen
  Integrationstest erfolgreich ausgeführt: Kanalabfragen, Metadaten, NaN,
  Mikrosekundenachsen, CSV-/TSV- und Parquet-Ausgabe sowie Fehlerbehandlung.

Wine-Prüfungen ersetzen keine Ausführung auf einem physischen Windows-System.
Die Paketprüfung prüft zusätzlich die installierten Programme.

Der zusätzliche strenge Clippy-Lauf mit `-D warnings` ist nicht warnungsfrei:
Stil- und Komplexitätshinweise betreffen unter anderem Indexschleifen,
verschachtelte Bedingungen, Tupeltypen und die Größe eines Worker-Enums.
Diese wurden nicht als Fehler der Messwertprüfung behandelt; die Release-Builds
und die oben genannten Laufzeittests sind erfolgreich.

## Windows-Installer

### Korrektur des MSI-Paketkopfs

Das zuerst veröffentlichte MSI wurde auf Windows 11 beim Öffnen abgewiesen,
obwohl der Wine-Test erfolgreich war. Die SummaryInformation-Eigenschaft PID 1
enthielt Codepage **65001 (UTF-8)**. Microsoft verlangt für diesen Paketkopf eine
**ANSI-Codepage**, unabhängig von der Codepage der Datenbanktabellen.
Der bisherige 0.5.9-Installer verwendet dort 1252.

Die Installer-Rezepte setzen deshalb ausdrücklich **Windows-1252** für die
SummaryInformation. Bei wixl 0.103 muss zusätzlich `Product/@Codepage` auf 1252
stehen, da diese Version den Wert in die SummaryInformation schreibt und
`Package/@SummaryCodepage` nicht auswertet. Eine Paketprüfung kontrolliert den
tatsächlich erzeugten Paketkopf. Die UTF-8-Daten in Dokumenten und Messdateien
werden dadurch nicht verändert.

Grundlagen: [Microsoft: Codepage Summary property](https://learn.microsoft.com/en-us/windows/win32/msi/codepage-summary)
und [msitools 0.103: Builder](https://github.com/GNOME/msitools/blob/v0.103/tools/wixl/builder.vala#L396).
Die nachstehenden Wine-Ergebnisse beziehen sich auf die Funktionstests; sie
ersetzten keine native Windows-Installer-Prüfung.

- Echte Vorgängerversion 0.5.9 in einem isolierten Wine-Profil installiert und
  anschließend mit dem 0.7.1-MSI aktualisiert. Die Vorgängerinstallation wurde
  erkannt und durch `RemoveExistingProducts` entfernt.
- Produktversion, Upgrade-/Downgrade-Regeln, Benutzer-Registrierungseinträge und
  Startmenüverknüpfung geprüft. Alle zwölf installierten Dateien stimmen mit
  den extrahierten MSI-Dateien überein.
- Alle drei Programme sind x64-PE-Dateien; ihre DLL-Importe beziehen sich nur auf
  Windows-Systembibliotheken.
- Der tatsächlich installierte Konverter verarbeitet die reale XY-Messung
  über HDF5 nach JSON mit 13.094 erhaltenen Samples.
- Stille Deinstallation erfolgreich: Dateien und die danach leeren
  Anwendungs-/Dokumentationsverzeichnisse wurden entfernt.

## Linux-Installer

- Debian-Paket `didis-scientific-imc-suite`, Version 0.7.1, Architektur amd64;
  Mindestanforderung **GLIBC 2.39**. Der Build ermittelt diese aus allen drei
  ausführbaren Programmen.
- Tatsächliche Installation mit `dpkg --install` erfolgreich. Die installierten
  Programme stimmen mit den gebauten Dateien überein; die zusätzlichen
  Aufrufnamen `scientific-suite` und `imc-convert` sind korrekt verknüpft.
- Installierte Oberfläche unter Xvfb/Software-OpenGL gestartet und alle acht
  Demoansichten erzeugt. Installierter Konverter: RAW → HDF5 → JSON mit
  2.402 erhaltenen Samples erfolgreich.
- Deinstallation mit `dpkg --purge` erfolgreich; Programme, Verknüpfungen,
  Desktopdatei, Symbol und Dokumentationsverzeichnis wurden entfernt.
- Die finale Paketdatei enthält zusätzlich die Standard-`md5sums`-Liste für
  die Dateiprüfung durch `dpkg`. Release-Downloads erhalten separate
  SHA-256-Prüfsummen.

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
- Sechs Parquet-Integrationstests bestanden, einschließlich exakter 64-Bit-Werte,
  komplexer Komponenten, Metadaten, leerer Datensätze sowie der Abweisung
  mehrdeutiger Zeitspalten und nicht exakt darstellbarer Integer-Zeitstempel.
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
