# Lokale Messdatenvorschau

Über **Datei → Lokale Messdatenvorschau …** lässt sich ein Vorschauempfänger
auf `127.0.0.1` starten. Ein Sender pro Sitzung ist möglich. Der Empfang
endet beim Schließen des Fensters oder nach dem Abschluss der Sitzung.

```powershell
cargo run --locked --bin imc_studio -- demo --connect 47821 --chunk-size 3 --pause-ms 300
cargo run --locked --bin imc_studio -- replay versuch.raw --channel 'Strom L1' --connect 47821
```

Diese Aufrufe senden simulierte bzw. aufgezeichnete Daten. Ohne `--connect`
geben sie wie bisher denselben Stream auf stdout aus. Das Qualitätsurteil
einer Prüfung muss sich auf die vollständige abgeschlossene Aufnahme stützen,
nicht auf den begrenzten Vorschaupuffer.

## Schnittstelle für einen lokalen Sender

Der Empfänger verarbeitet JSON-Objekte, je eines pro Zeile (NDJSON, UTF-8).
`start` ist der nullbasierte Index des ersten Samples im jeweiligen Kanal.
Für Zeitkanäle ist X in Sekunden und streng aufsteigend. `null` für einen
fehlenden Y-Wert sowie `"Infinity"` und `"-Infinity"` werden unterstützt.
Fehlende Startindizes werden als Lücken angezeigt; ein unvollständiger
Verbindungsabbruch gilt nicht als abgeschlossene Sitzung.

```json
{"event":"started","protocol":1,"mode":"external","source":"Lokaler Sender","channels":1}
{"event":"channel","id":0,"name":"Strom L1","unit":"A","x_unit":"s","x_is_time":true}
{"event":"trigger","channel":0,"timestamp":"2026-01-01T00:00:00Z"}
{"event":"samples","channel":0,"start":0,"x":[0,0.001],"y":[0,20]}
{"event":"channel_finished","channel":0}
{"event":"finished","channels":1}
```

Ein `channel`-Ereignis kann optional die erwartete Samplezahl (`samples`)
angeben. `started` und `channel` können den gespeicherten
`trigger_time`-Zeitstempel enthalten. Die Vorschau zeigt zuletzt
empfangene Werte, sendet aber keine Steuerkommandos.

## Grenze zur echten STUDIO-Anbindung

Für reale Samples muss ein kompatibler Adapter über den dokumentierten
[imc STUDIO API-Zugriff](https://www.imc-tm.de/fileadmin/Public/Downloads/Datasheets/imc_API/TD_imc_API.de.pdf#page=3)
die Daten liefern. Die offizielle API verwendet .NET-Komponenten und
benötigt eine passende Herstellerlizenz. Die Rust-Suite enthält keine
solchen Herstellerkomponenten. Geräteverbindung, Rückmeldungen zu
Start/Stopp und Qualität realer Streams sind am Prüfstand zu verifizieren.
