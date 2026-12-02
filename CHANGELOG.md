# Änderungen

Der Abschnitt einer Version erscheint beim Veröffentlichen automatisch als Text des Releases auf GitHub,
der Hinweis zum Installieren wird darunter angehängt. Neue Version: oben einen Abschnitt `## <Version>`
anlegen – genau die Nummer aus `src-tauri/Cargo.toml`, ohne „v“.

## 1.3.1

### Neu

- **Verschieben statt Kopieren:** Auf dem Startbildschirm wählst du jetzt zwischen *Kopieren* (Originale bleiben im Quellordner) und *Verschieben*. Die Wahl gilt pro Bild: Unten in der Leiste stellst du jederzeit um, und was du ab dann einsortierst, wird verschoben bzw. kopiert. Verschobene Bilder tragen in der Filmleiste einen kleinen Pfeil; neben dem Dateinamen steht „wird verschoben“ bzw. „kopiert“ – ein Klick darauf stellt das einzelne Bild um. Erst beim Abschließen entfernt ShotSort die Originale der verschobenen Bilder aus dem Quellordner, nach Rückfrage und nur, wenn jede Datei nachweislich unverändert in einem Zielordner liegt. Sie kommen in den Papierkorb; auf Speicherkarten, USB-Sticks und Netzlaufwerken (dort gibt es keinen) weist ShotSort deutlich darauf hin, dass endgültig gelöscht wird.
- **Gelöschte Zielordner werden wieder angelegt:** Gibt es einen Zielordner nicht mehr (z. B. im Explorer gelöscht), bietet ShotSort beim Start an, ihn neu anzulegen; die Fehlermeldung beim Einsortieren hat dafür den Knopf „Ordner anlegen“. Fehlt das ganze Laufwerk, legt ShotSort bewusst nichts an.

### Behoben

- **macOS: Papierkorb ohne Rückfrage zur Finder-Steuerung:** Gelöschte Bilder und verschobene Originale landen jetzt über die Systemfunktion im Papierkorb. Bisher fragte macOS, ob ShotSort den Finder steuern darf – wer das ablehnte, konnte danach gar nichts mehr in den Papierkorb legen. Schlägt das Entfernen doch einmal fehl, nennt ShotSort jetzt den Grund.
- **Farben fehlten in der installierten App:** Die Farben der Zielordner, die Kopier-Punkte in der Filmleiste und das Ordner-Symbol oben links wurden seit 1.2.0 in der installierten Version nicht angezeigt (nur grau bzw. gar nicht). Ursache war eine Sicherheitseinstellung beim Bauen der App, die Farbangaben direkt im Seitenaufbau blockierte.
- **Gespeicherte Sitzungen bleiben erhalten:** Beim Öffnen von *Einstellungen → Speicher* konnte eine Sitzung gelöscht werden, wenn ihre Datei gerade nicht lesbar war (z. B. kurz gesperrt durch einen Virenscanner oder ein Sync-Programm). Jetzt werden nur noch eindeutig leere Reste älterer Versionen entfernt.
- **Abbrechen beim Einlesen beendet das Einlesen wirklich:** Bisher lief es im Hintergrund weiter und bremste z. B. ein gleich danach gestartetes Shooting. Ein neues Einlesen beendet außerdem automatisch ein noch laufendes altes.
- **Strg + , auf dem Startbildschirm:** Der gewählte Quellordner und die Zielordner bleiben erhalten, wenn man so die Einstellungen öffnet – wie schon beim Zahnrad.

### Verbessert

- **Filmleiste reagiert schneller:** Nach schnellem Scrollen erscheinen die Vorschaubilder dort, wo man anhält, zuerst – statt erst alle, an denen man vorbeigescrollt ist. Die Arbeit im Hintergrund wartet so lange.
- **Filmleiste und Raster deutlich flüssiger:** Bei großen Shootings baut die Oberfläche nur noch die sichtbaren Kacheln auf, statt bei jedem neuen Vorschaubild alle neu zu vermessen. Vorschaubilder erscheinen beim Scrollen etwa doppelt so schnell, auch die Pfeiltasten laufen ruhiger.
- **Schnelleres Öffnen und Fortsetzen:** ShotSort merkt sich die Aufnahmezeiten der Bilder. Beim nächsten Öffnen desselben Ordners werden sie nur noch bei neuen oder geänderten Bildern aus den Dateien gelesen – das war bisher der größte Teil der Wartezeit beim Einlesen.
- **Flüssiges Blättern mit gehaltener Pfeiltaste:** Solange die Taste gedrückt ist, zeigt ShotSort sofort das Vorschaubild jedes Bildes. Das große Bild und die Bildinfos werden erst geladen, wenn man anhält oder loslässt – vorher stauten sich Abfragen für alle übersprungenen Bilder, und das Bild, bei dem man stehen blieb, kam erst nach Sekunden. Auch ein einzelner Bildwechsel ist spürbar schneller.
- **Beim schnellen Scrollen lädt die Filmleiste nur, wo man anhält:** Vorbeiziehende Vorschaubilder werden übersprungen.
- **Weniger Rechenlast nebenbei:** Der pulsierende Live-Punkt lässt die App nicht mehr ununterbrochen neu zeichnen, die Scrollleiste der Filmleiste misst beim Scrollen nicht mehr alles neu, und in der Ansicht ohne Rahmen liegen die Leisten fast deckend statt mit rechenintensiver Unschärfe über dem Bild.
- **Fertige Vorschaubilder ohne Rückfrage:** Schon beim Einlesen merkt sich ShotSort, welche Vorschaubilder im Speicher liegen, und zeigt sie direkt an. Nur fehlende werden noch erzeugt. Lässt sich eines nicht anzeigen, wird es neu erstellt.
- **Weniger Last im Hintergrund:** Während der Schärfe-Bewertung speichert ShotSort höchstens alle 10 Sekunden statt nach jeweils 6 Bildern, und Speichern hält die Oberfläche nicht mehr auf.
- **Vorschaubilder werden im Hintergrund vorbereitet:** Nach dem Öffnen eines Shootings erstellt ShotSort nach und nach die Vorschaubilder aller Bilder, ab dem aktuellen Bild. Danach ist das Scrollen überall sofort flüssig. Die Schärfe-Bewertung legt sie gleich mit an, ohne doppelte Arbeit.
- **Hintergrundarbeit wird angezeigt:** Unten in der Leiste steht „Bilder werden vorbereitet · 340 von 1.200“, solange Vorschaubilder und Schärfe-Bewertung laufen (erst ab 2 Sekunden Dauer). Der Filter „Möglicherweise unscharf“ zeigt „Bewertung läuft“, bis alle Bilder bewertet sind. Beim Fortsetzen einer Sitzung zählt er nur, was wirklich noch fehlt – Schärfe-Werte werden laufend gesichert, vorhandene Vorschaubilder übersprungen.
- **Kleinerer Vorschau-Speicher bei RAW-Dateien:** Die große eingebettete Vorschau (2–8 MB je Bild) wird nur noch gespeichert, wenn ein Bild wirklich groß angezeigt wird – nicht mehr für jedes Bild, das im Hintergrund bewertet wird.
- **Startbild beim Programmstart:** Unter Windows erscheint sofort nach dem Doppelklick ein Startbild mit Logo und laufendem Ladebalken – statt mehrere Sekunden lang ein leeres Fenster, während Windows den Browser-Baustein (WebView2) startet. Danach geht es nahtlos in den Ladebildschirm und den Startbildschirm über, im gewählten Farbschema.

## 1.3.0

### Neu

- **Live beim Fotografieren:** ShotSort beobachtet den Quellordner während der Sitzung. Neue Bilder – etwa beim Fotografieren mit Kabel am Laptop – erscheinen nach wenigen Sekunden in der Filmleiste. Wer gerade beim letzten Bild ist, springt automatisch zum neuen. Dateien, die noch geschrieben werden, kommen erst, wenn sie fertig sind. Ein- und ausschalten über „Live“ unten rechts oder unter *Einstellungen → Sortieren*.
- **Schnellstart:** Ein Klick legt für das Shooting einen Ordner mit deinen gewohnten Zielordnern an, z. B. `D:\Fotos\2026-11-28 Hochzeit\Beste` und `…\Kunde`. Basisordner, Ordnername und Zielordner stellst du unter *Einstellungen → Schnellstart* ein. Bei eingesteckter Speicherkarte geht es direkt über „Mit Schnellstart“.
- **Speicher-Übersicht** unter *Einstellungen → Speicher*: Größe des Vorschau-Speichers mit „Leeren“ und alle gespeicherten Sitzungen mit „Vergessen“.
- **Hinweis bei Cloud-Ordnern:** Liegt ein Zielordner in OneDrive, Dropbox, Google Drive, iCloud oder Nextcloud, weist ShotSort darauf hin – dort wird jede Kopie sofort hochgeladen.

### Verbessert

- **Einstellungen neu geordnet:** Seitenleiste mit Allgemein, Sortieren, Kopieren, Schnellstart, Tastenbelegung, Speicher und Über ShotSort.
- **Vorschauen werden aufgeräumt:** RAW-Vorschauen, die älter als 60 Tage sind, entfernt ShotSort beim Beenden. Bisher blieben sie für immer liegen.
- **Letzte Sitzungen:** Entfernte Einträge machen Platz für ältere Sitzungen, und „Alle Sitzungen anzeigen“ führt zur vollständigen Liste. Bisher fielen Sitzungen nach der zwölften unsichtbar aus der Liste.
- **Nur ein Fenster:** Ein zweiter Start von ShotSort holt das offene Fenster nach vorne, statt ein zweites zu öffnen.
- Ruhigere Knöpfe: „Entfernen“ und „Löschen“ sind beim Darüberfahren nicht mehr rot hinterlegt.
