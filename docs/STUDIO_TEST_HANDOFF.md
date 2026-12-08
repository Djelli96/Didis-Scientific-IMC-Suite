# Prüfübergabe aus imc STUDIO

STUDIO bleibt für Geräteführung und Aufzeichnung zuständig. `imc_finalize`
wertet **eine bereits abgeschlossene Datei** mit einem Suite-Prüfprofil aus.
Das Rust-Programm startet keine Messung, beobachtet keine Ordner und benötigt
keine imc Live-API.

## Einmal manuell prüfen

```powershell
imc_finalize.exe --recording 'C:\Pruefstand\Messungen\lauf-042\strom.raw' --profile 'C:\Pruefstand\Profile\stromstoss.json' --run-id lauf-042 --output 'C:\Pruefstand\Auswertung'
```

Wird nur der abgeschlossene Messordner übergeben, muss sein Dateiname
ausdrücklich angegeben werden. Bei mehreren Dateien wird nicht automatisch
die neueste oder erste ausgewählt.

```powershell
imc_finalize.exe --folder 'C:\Pruefstand\Messungen\lauf-042' --measurement strom.raw --profile 'C:\Pruefstand\Profile\stromstoss.json' --run-id lauf-042 --output 'C:\Pruefstand\Auswertung'
```

Für lokale Rust-Builds: `cargo run --locked --bin imc_finalize --` vor die
Argumente setzen. Im Sequencer stattdessen den absoluten Programmpfad wählen.

## In STUDIO einrichten

1. Im Experiment die Aufzeichnung und den Zielordner konfigurieren. Jedem
   Lauf einen eindeutigen **stabilen** Bezeichner zuordnen, z. B. aus der
   vorhandenen Prüflaufnummer, nicht aus „neueste Datei“.
2. Den Sequencer-Befehl für eine externe Anwendung (`imc_finalize.exe`)
   nach **vollständigem Speichern und Schließen** der Aufnahme ausführen.
   Die Programmierschnittstelle dokumentiert dafür das vollständige Schließen
   eines Messordners als `MeasurementFolder_Closed`. Die Verfügbarkeit der
   Ereignisbindung, Platzhalter und externen Befehle in der konkreten Edition
   prüfen und zunächst mit einer abgeschlossenen Testaufnahme verifizieren.
3. Die konkrete Aufnahmedatei – alternativ den Messordner und den exakten
   Dateinamen – sowie Profil, Lauf-ID und einen festen Ausgabeordner übergeben.
   Für Pfade mit Leerzeichen die jeweiligen Argumente des Aufrufs quotieren.
4. Falls die verwendete STUDIO-Version auf externe Prozesse warten und deren
   Rückgabecode nutzen kann, die Rückgabecodes separat behandeln. Andernfalls
   den abgeschlossenen Bericht anhand der Lauf-ID auslesen. Ein gestarteter
   Prozess oder die bloße Existenz einer Aufnahme ist kein gültiges Ergebnis.

Herstellerreferenzen: [STUDIO-Sequencer, Datenblatt S. 13](https://www.imc-tm.de/fileadmin/Public/Downloads/Datasheets/imc_STUDIO/TD_imc_STUDIO.de.pdf#page=13)
und [Programmierhandbuch, Messordnerereignisse S. 96](https://www.imc-tm.com/fileadmin/Public/Downloads/Manuals/imc_STUDIO/imc_STUDIO-ProgrammingInterface-Manual.pdf#page=96).
Diese Konfiguration ist nicht am Herstellerprogramm oder an Hardware getestet.

## Ergebnisse und Wiederholung

Der Laufordner enthält `report.json`, `report.pdf` und `handoff.json`.
Die Übergabe protokolliert die kanonische Eingabedatei, SHA-256-Fingerabdrücke
der Aufnahme, des Profils und beider Berichte sowie den Rückgabecode:

| Code | Bedeutung |
|---|---|
| 0 | Bestanden |
| 1 | Nicht bestanden |
| 2 | Nicht entscheidbar |
| 3 | Fehler beim Aufruf oder bei der Übergabe; kein neues Prüfergebnis |

Ein erfolgreicher Aufruf oder eine Wiederholung geben den Berichtspfad und
den Befund als kleines JSON-Objekt auf stdout aus. Für dieselbe Lauf-ID,
dieselbe Aufnahme und dasselbe Profil unter demselben Ausgabeordner
werden vorhandene **unveränderte** Berichte wiederverwendet. Eine geänderte
Datei, ein geändertes Profil oder veränderte Berichte führen zum Fehler, nicht
zum Überschreiben. Bei bewusst neuer Bewertung eine neue ID vergeben.
Die ID darf 1–64 Kleinbuchstaben, Ziffern, Bindestriche und Unterstriche enthalten
und muss mit einem Kleinbuchstaben oder einer Ziffer beginnen.

Die Aufnahme darf während des Aufrufs nicht geschrieben werden; der
explizite Aufruf aus dem abgeschlossenen Lauf ist die Übergabegrenze.
Temporäre Verzeichnisse und Sperrdateien im Ausgabeordner sind **keine**
fertigen Prüfberichte.
