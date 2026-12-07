# Windows-Installer 0.7.1, Revision r2

Das ursprüngliche Paket wurde auf Windows 11 beim Öffnen abgewiesen. Die
SummaryInformation verwendete UTF-8/65001 statt einer ANSI-Codepage. Revision r2
setzt den Paketkopf auf Windows-1252; die Datenbank-Codepage und die Inhalte der
Messdateien sind davon unabhängig.

[Microsoft beschreibt für SummaryInformation eine ANSI-Codepage](https://learn.microsoft.com/en-us/windows/win32/msi/codepage-summary).
Beide Buildskripte prüfen das erzeugte MSI jetzt mit
[validate-msi.py](../installer/validate-msi.py). Die Prüfung verwirft den
ursprünglichen Paketkopf und akzeptiert Revision r2 sowie den 0.5.9-Installer.
17 gezielte Struktur- und Metadatenprüfungen waren erfolgreich.

## Native Windows-Prüfung

[GitHub-Actions-Lauf 47778001447](https://github.com/Djelli96/Didis-Scientific-IMC-Suite/actions/runs/47778001447)
auf **Microsoft Windows Server 2022 Datacenter, 10.0.20348.0**:

| Prüfung | Rückgabecode |
|---|---:|
| Neues MSI: `MsiOpenDatabaseW` | 0 |
| Neues MSI: `MsiOpenPackageExW` | 0 |
| Stille Installation | 0 |
| Installierter Konverter: `--help` | 0 |
| Stille Deinstallation | 0 |

Der Test prüfte diese tatsächliche Download-Datei:

`Didi-Scientific-IMC-Suite-Setup-0.7.1-x64-r2.msi`

SHA-256:

`3f7b743f8ca6c3ad001ff182eed4cc868494809380fbebf6ddd0fcc66d5804e6`

**Grenze des Nachweises:** Der Windows-Server-Runner konnte auch das ursprüngliche
MSI mit beiden Open-APIs öffnen. Der konkrete Fehler des Windows-11-Systems wurde
dort deshalb nicht reproduziert. Der korrigierte Installer wurde nativ geprüft;
eine erfolgreiche Installation auf dem betroffenen Windows-11-System ist damit
noch nicht bestätigt. Die frühere Wine-Prüfung war dafür ebenfalls kein Nachweis.
