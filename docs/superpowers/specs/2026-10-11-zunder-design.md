# Zunder – Design

- **Datum:** 2026-10-11
- **Status:** freigegeben
- **Stichtag Umstieg:** Ende November 2026 (früher ist willkommen, Qualität geht vor)

## 1. Ziel und Erfolgskriterien

Zunder ersetzt ClickUp als persönliche Aufgabenverwaltung. Es ist kein Testprojekt: **Zunder ist fertig, wenn ClickUp gekündigt ist.**

Was an ClickUp stört und was Zunder deshalb anders macht:

| Problem mit ClickUp | Antwort von Zunder |
|---|---|
| Web, Desktop und vor allem Mobile sind langsam, mobil unübersichtlich | Tempo-Budget (< 100 ms je Interaktion), offline-first, eine schlanke UI |
| Zu teuer | Selbst gehostet, ein Container |
| KI überall | Keine KI-Features im MVP; später höchstens ein enges, typisiertes Urteil (Abschnitt 10) |
| Zu viele ungenutzte Features (Whiteboard, Chat …) | Nur Aufgaben. Gute Defaults statt Konfigurierbarkeit |

Erfolgskriterien:

1. ClickUp ist gekündigt, alle bestehenden Aufgaben sind importiert.
2. Alle bestehenden Claude-Skills, die heute die ClickUp-MCP nutzen, laufen gegen den Zunder-MCP.
3. Jede Interaktion in der UI wirkt in unter 100 ms, der Kaltstart der Web-UI liegt unter 1 s.
4. Mobile ist voll nutzbar (nach dem Umstieg, Etappe E4).

**Nutzerkreis:** eine Person. Mehrbenutzerbetrieb wird nicht gebaut, aber auch nicht verbaut: Datensätze haben einen Besitzer, es gibt keine Rollen und keine Einladungen.

**Leitprinzip:** Gute Defaults statt Konfigurierbarkeit. Feste Typen, ein fester Status-Workflow, keine Custom Fields. Änderungen passieren im Code, nicht in Einstellungsdialogen.

## 2. Datenmodell

### Struktur (PARA)

- **Bereich** (Lebensbereich): Name, Vault-Verknüpfung über `zunder_id`, Zustand `aktiv` oder `archiviert`.
- **Projekt**: gehört immer zu genau einem Bereich. Status `aktiv`, `pausiert` oder `abgeschlossen`. Art `standard` oder `dev`. Ein Dev-Projekt trägt zusätzlich das GitHub-Repo (`owner/name`).
- **Aufgabe**: hängt an genau einer Stelle:
  - **Inbox** – uneingeordnet, soll auf null kommen
  - **Lose** – bewusst ohne Zuordnung, bleibt so
  - **Bereich** – laufende Verantwortung ohne Projekt
  - **Projekt**

### Felder einer Aufgabe

| Feld | Bemerkung |
|---|---|
| `id` | CUID2 (24 Zeichen), clientseitig erzeugt (offline-tauglich); alte UUIDs werden fest umgerechnet |
| `title` | Pflicht |
| `description` | Markdown |
| `type` | siehe unten |
| `status` | siehe unten |
| `parent_id` | Unteraufgaben in beliebiger Tiefe |
| `due` | Datum oder Datum mit Uhrzeit |
| `remind_at` | Zeitpunkt für eine Erinnerung |
| `vault_links` | Verweise auf Notizen im Obsidian-Vault |
| `links` | externe Links |
| `phoenix` | optional: Rolle (`feuer_schritt` oder `flamme`) und Feuer-Kennung (z. B. `2026-W45`) |
| `recurrence` | optional: Rhythmus einer wiederkehrenden Aufgabe (alle n Tage, Wochen, Monate oder Jahre; ab Fälligkeit oder ab Erledigung), siehe „Rhythmen“ |
| `recurrence_prev` | nur vom Server: die Vorgängerin in einer Serie |
| `source` | nur vom Server: welcher Client die Aufgabe angelegt hat (Zunder, Claude, ein Eingang); einmal beim Anlegen festgehalten, im Detail als „Erstellt … über …“ |
| `goal_id` | optional: das Ziel, dem die Aufgabe dient (Entität `goal`); Unteraufgaben zählen für das Ziel ihrer Wurzelaufgabe. Entwurf [2026-11-23](2026-11-23-ziele-heute-logbuch-design.md), Vertrag 2.4 |
| `planned_on` | optional: der Tag, für den die Aufgabe in Heute eingeplant ist (Entwurf 2026-11-23, 5) |
| `day_rank` | optional: Reihenfolge innerhalb des geplanten Tages, unabhängig von `rank` (Entwurf 2026-11-23, 5) |
| `flame_log` | nur vom Server: abgeschlossene Flammen `{start, end}` der Aufgabe, Grundlage für Minuten je Ziel und Logbuch (Entwurf 2026-11-23, 4.2) |
| `claimed_by`, `claim_expires_at` | Reservierung durch einen Agenten (Dev-Modus) |
| `plan`, `branch`, `pr_url` | strukturierte Ergebnisse aus dem Dev-Modus |
| `session_url`, `ask_summary` | Link zum Chat des Agenten und Kurzfassung der offenen Rückfrage ([Entwurf 2026-12-01](2026-12-01-rueckfrage-leiste-design.md)) |
| `timing_ref` | Verknüpfung zum Timer in Timing (Abschnitt 6) |
| `clickup_id` | nur importierte Aufgaben |

### Typen

- `aufgabe` – überall
- `bug`, `feature` – nur in Dev-Projekten

Einen Typ „Epic“ gibt es nicht. Eine Aufgabe mit Unteraufgaben ist das Epic.

### Status

Ein Workflow für alles:

```
offen → in_arbeit → [review] → erledigt
            ↕
        blockiert              verworfen (jederzeit)
```

- `review` gibt es nur in Dev-Projekten (offener PR).
- `feedback` („Rückfrage“) gibt es nur in Dev-Projekten: Ein Agent wartet auf eine Antwort, Entscheidung oder Freigabe des Menschen. Anders als `blocked` (wartet auf andere Aufgaben, Dienste oder Dritte) liegt der Ball bei mir; das Board zeigt sie als markierte Karte in „In Arbeit“ und in der Leiste „Wartet auf dich“, die Seitenleiste zählt sie an „Dev“. Der Agent liefert eine Kurzfassung (`ask_summary`) und kann einen Chat-Link (`session_url`) angeben; ein Warte-Token (`answer_wait`) lässt ihn tokenfrei auf die Antwort warten (siehe [Entwurf](2026-12-01-rueckfrage-leiste-design.md)). Mit `questions` oder `approval` in `update_task`/`create_task` schreibt der Server den Frage-Kommentar samt `ask` selbst und setzt `ask_summary`, wenn es fehlt ([Entwurf](2026-12-01-strukturierte-rueckfrage-design.md)).
- Kein separates „archiviert“: Erledigte und verworfene Aufgaben verschwinden nach einigen Tagen aus den Standardansichten, bleiben aber durchsuchbar.
- Eine Elternaufgabe zeigt den Fortschritt ihrer Unteraufgaben (z. B. 3/5) und folgt ihnen im Status: Beginnt die Arbeit an einer Unteraufgabe, wird eine offene Elternaufgabe „in Arbeit“; ist die letzte Unteraufgabe abgeschlossen (mindestens eine erledigt), wird eine offene oder laufende Elternaufgabe „erledigt“. Blockierte, wartende (Rückfrage), im Review stehende und abgeschlossene Elternaufgaben bleiben, wie sie sind. Wird sie von Hand auf `erledigt` gesetzt, während Unteraufgaben offen sind, gibt es einen Hinweis.

Im Code heißen die Status englisch (`open`, `in_progress`, `feedback`, `review`, `blocked`, `done`, `dropped`), in der UI deutsch.

### Phönix als Querschnitt

Das persönliche Produktivitätssystem (Wochenzyklen „Feuer“, Deep-Work-Blöcke „Flammen“) ist **kein Container**, sondern eine Markierung. Eine Aufgabe in jedem Bereich oder Projekt kann zugleich Feuer-Schritt oder Flamme sein. Die Phönix-Sicht filtert danach. Längere Zyklen, Ziele und Reviews bleiben im Vault und im Kalender.

### Rhythmen (wiederkehrende Aufgaben)

Nachträglich (2026-10-15) ins MVP geholt, Anlass: Serien wie „Odoo absenden und Stunden bestätigen“ an jedem Monatsletzten. Ein Rhythmus ist ein Feld der Aufgabe, keine eigene Entität und keine RRULE.

- **Form:** alle *n* Tage, Wochen, Monate oder Jahre. Wöchentlich optional an bestimmten Wochentagen, monatlich und jährlich optional an einem festen Tag des Monats oder am Monatsletzten (jährlich im Monat des Ankers), sonst am Tag des Ankers: ab Fälligkeit der Tag der Fälligkeit, ab Erledigung der Tag der Erledigung.
- **Anker:** ab Fälligkeit (fester Kalender: jeden Monatsletzten, auch wenn man am 3. erledigt) oder ab Erledigung (n Einheiten nach dem Abschluss, z. B. „Filter wechseln, 3 Monate nach dem letzten Wechsel“).
- Ein Rhythmus braucht eine Fälligkeit und geht nur an Aufgaben ohne Elternaufgabe.
- **Ablauf:** Es gibt immer nur die aktuelle Instanz. Wird sie erledigt oder verworfen, legt der Server die nächste als neue Aufgabe an (gleicher Titel, gleiche Stelle, neue Kennung, neue Fälligkeit), auch wenn ein Gerät offline angelegt und abgehakt hat. Wer die Serie beenden will, entfernt den Rhythmus; beim Verwerfen fragt die Oberfläche deshalb, ob nur diese Instanz oder die Serie enden soll.
- **Keine Lawine:** Wer eine Serie wochenlang liegen lässt, bekommt beim Abschluss nur eine nächste Instanz, und zwar am ersten Termin, der nicht vor heute liegt.
- **Rückgängig:** Abschließen, wieder öffnen, erneut abschließen erzeugt keine zweite Instanz. Erst wenn die Folgeinstanz gelöscht ist, entsteht beim nächsten Abschluss wieder eine.
- Kalenderregeln: Der 31. wird in kürzeren Monaten zum Monatsletzten, ohne dass die Serie wandert (31.01. → 28.02. → 31.03.); jährlich bleibt der 28.02. immer der 28.02., der 29.02. wird in Gemeinjahren zum 28.02. und kehrt in Schaltjahren zurück (29.02. → 28.02. → … → 29.02.), „am Monatsletzten“ im Februar ist jeder Februarletzte; die nächste Instanz einer jährlichen Serie liegt immer in einem späteren Jahr als die Fälligkeit, und wer eine Instanz in einen anderen Monat verschiebt, verschiebt die Serie mit; eine Uhrzeit bleibt über die Zeitumstellung dieselbe Ortszeit (Ausnahme: eine Uhrzeit in der übersprungenen Stunde rückt dauerhaft eine Stunde später).
- Aufgaben, die in Zunder einen Rhythmus tragen, lässt ein erneuter ClickUp-Import in Ruhe.

Die genauen Regeln stehen im Vertrag (2.4, 2.5, 3.1).

### Bewusst nicht im Modell

- ~~**Kommentare.** Stattdessen ein automatisches Änderungsprotokoll je Aufgabe.~~ Nachträglich (2026-10-12) doch aufgenommen: Agenten posten Zwischenstände als Kommentar, statt die Beschreibung zu überschreiben (Vertrag 2.4, Entität `comment`). Das Änderungsprotokoll bleibt. Strukturierte Rückfragen und Freigaben tragen zwei optionale Kommentar-Felder: `ask` am Frage-Kommentar (Fragen mit Optionen oder Freigabe mit `document`, `decisions`, `notes`; Entwurf [2026-12-01](2026-12-01-strukturierte-rueckfrage-design.md)) und `answers` am Antwort-Kommentar (je Frage `selected`/`other`, bei Freigaben `verdict` und `decisions`); den Kommentartext schreibt weiterhin lesbar jemand mit, damit jeder Client den Verlauf versteht.
- Custom Fields, Prioritäten, Tags.
- ~~Wiederkehrende Aufgaben (nicht im MVP; das Modell verbaut sie nicht).~~ Nachträglich (2026-10-15) doch aufgenommen: Feld `recurrence`, siehe „Rhythmen“ oben (Vertrag 2.4, 3.1).
- Eigenes Zeittracking (übernimmt Timing, Abschnitt 6).

## 3. Architektur

```
                 ┌──────────── zunder-server (Rust, axum) ─────────────┐
 Web-UI ──HTTP──▶│ Sync-API   │ /mcp (Agenten, Claude) │ Timing-Brücke │
 Tauri-App ─────▶│            zunder-core            │               │
 (E4)            │            SQLite                 │               │
                 └──────────────────────────────────────────────────────┘
  zunder-import (CLI): ClickUp-API → Zunder, Zuordnung clickup_id → zunder_id
```

| Baustein | Aufgabe |
|---|---|
| `zunder-core` | Rust-Crate: Domänenmodell, Validierung, Operationen, Hybrid Logical Clock, Merge. Von Server und Tauri-App gemeinsam genutzt. |
| `zunder-server` | axum, SQLite, Sync-API, MCP-Endpoint, Timing-Brücke, liefert die Web-UI aus. Ein Container hinter einem Reverse Proxy. |
| `zunder-web` | TypeScript-UI (SolidJS). Läuft im Browser und in der Tauri-Hülle. |
| `zunder-app` | Tauri 2 für Desktop, iOS und Android, mit lokaler SQLite über `zunder-core` (E4). |
| `zunder-import` | CLI für den einmaligen ClickUp-Import. |

**Login:** OIDC (Pocket-ID). Für Agenten und MCP gibt es API-Tokens, die einzeln widerrufbar sind. Fremde Server, die nur Aufgaben in ein bestimmtes Projekt einwerfen sollen (z. B. Rückmeldungen aus der iuk-suite), bekommen statt eines API-Tokens einen Eingang: einen eigenen, einzeln widerrufbaren Token, der nur anlegen kann.

**Hosting:** All-in-one in einem Container. Eine getrennte Auslieferung der Web-UI (z. B. über Cloudflare) bleibt später möglich.

## 4. Sync (offline-first)

- Jede Änderung ist eine **Operation**: `op_id` (CUID2), Entität, Feld, Wert, HLC-Zeitstempel.
- Clients schicken Operationen (`push`) und holen alle Operationen seit ihrem letzten Cursor (`pull`).
- Der Server ist die Autorität. Er speichert das Operations-Log und den materialisierten Zustand.
- **Konfliktauflösung:** Last-Writer-Wins pro Feld nach HLC. Für einen einzelnen Nutzer reicht das. Eine CRDT-Bibliothek wird bewusst nicht eingesetzt.
- Operationen sind idempotent (`op_id`). Ungültige Operationen werden vom Kern abgelehnt und mit Grund an den Client zurückgemeldet. Nichts verschwindet still.
- Die Web-UI nutzt **von Anfang an dasselbe Protokoll**, zunächst online mit optimistischen Updates. Offline-Fähigkeit im Browser ist später nur ein lokaler Speicher, kein Umbau. Die Tauri-App bringt in E4 lokale SQLite mit.

## 5. MCP und Dev-Modus

Der MCP-Server läuft im Backend unter `/mcp` (Streamable HTTP) und ist damit für Claude Code, claude.ai und andere Agenten von überall erreichbar.

**Werkzeuge** liegen semantisch nah an den heute genutzten ClickUp-Aufrufen, damit die Skill-Umstellung weitgehend mechanisch ist:

`filter_tasks`, `get_task`, `create_task`, `update_task`, `move_task`, `delete_task`, `search`, dazu für den Dev-Modus `claim_task`, `release_task` und `decompose_task`.

- Jedes Werkzeug, das eine Aufgabe adressiert, akzeptiert auch eine `clickup_id` und löst sie auf. Bestehende Verweise im Vault bleiben dadurch gültig.
- **Dev-Modus:** Zunder ersetzt GitHub Issues für eigene Projekte. Agenten arbeiten vollständig auf dem Board: Aufgaben anlegen, zerlegen, reservieren (mit Ablaufzeit), Status setzen sowie Plan, Branch und PR-Link an die Aufgabe schreiben. GitHub bleibt für Code und PRs.

## 6. Integrationen

**Vault (Obsidian) – geteilte Identität statt geteilter Dateien**

- Aufgaben leben nur in Zunder. Der Vault sieht sie über den MCP und über Links.
- Bereiche und Projekte existieren in beiden Welten, verbunden über `zunder_id` im Frontmatter, nicht über den Pfad. Verschieben und Umbenennen im Vault bricht nichts.
- Abgeglichen werden nur Name, Status und Bereichszugehörigkeit. Den Inhalt einer Notiz fasst Zunder nie an.
- Stufe 1 (MVP): Anlegen aus dem Vault läuft über Claude bzw. den MCP. Stufe 2 (später): automatischer Abgleich, der Vault-Änderungen selbst erkennt.
- Checkboxen in Daily Notes werden nicht synchronisiert, sondern weiterhin per Skill triagiert, dann nach Zunder.

**Timing (Zeittracking)**

- Ziel: Die Aktion „Flamme starten“ an einer Aufgabe startet über die Timing-Web-API einen Timer, „beenden“ stoppt ihn. Zunder speichert nur `timing_ref`.
- Fallback, falls die Automatik nicht trägt: Zunder speichert Start- und Endzeitstempel an der Aufgabe, ohne Berichte. Auswertungen laufen über Timing.

**Erinnerungen**

- `remind_at` und `due` sind ab Tag 1 im Modell.
- Zustellung als lokale Benachrichtigung der Tauri-App. Das Gerät kennt alle Aufgaben und plant Erinnerungen selbst, ohne Netz und ohne Push-Server.
- Fallback, falls E4 sich verzögert: Web-Push.
- Server-Push (APNs) erst, wenn ein Agent aktiv benachrichtigen soll.

## 7. Oberfläche und Modi

Modi sind Sichten auf dieselben Daten, keine getrennten Apps.

| Sicht | Inhalt |
|---|---|
| **Heute** | Eine Reihenfolge ohne Uhrzeiten und ohne Rot: Eingeplantes, Liegengebliebenes, Fälliges; eine Aufgabe im Fokus (laufende Flamme oder die erste), dazu Erinnerungen von heute. Startbildschirm. Seit 2026-11-23, siehe [Entwurf](2026-11-23-ziele-heute-logbuch-design.md). |
| **Inbox** | Uneingeordnetes. Pro Aufgabe zuordnen, lose markieren oder verwerfen, jeweils mit einer Taste bzw. einem Wisch. |
| **Lose** | Bewusst ungeordnete Aufgaben. |
| **Bereiche → Projekte** | Baum links, Aufgaben rechts. Projekte als Liste, Dev-Projekte standardmäßig als Board (Spalten Offen, In Arbeit, Review, Blockiert, Erledigt; darüber die Leiste „Wartet auf dich“ bei Rückfragen). Umschaltbar. |
| **Dev** | Board über alle Dev-Projekte mit Reservierungen, Branch und PR. |
| **Phönix** | Aktuelles Feuer: Feuer-Schritte und Flammen über alle Bereiche, mit „Flamme starten“. |
| **Ziele** | Aktive Ziele mit dem Input der Woche (Züge, Flammen-Minuten, Leitzahl ruhig daneben). Seit 2026-11-23. |
| **Erledigt** | Logbuch: je Tag Erledigtes und „Daran gearbeitet“ mit Flammen-Minuten. Seit 2026-11-23. |
| **Suche** | Befehlspalette (⌘K) für Aufgaben, Projekte und Aktionen. |

- **Schnellerfassung** überall per Tastenkürzel bzw. großem ＋ auf dem Handy. Ein Titel genügt, die Aufgabe landet in der Inbox. Optionale Kurzschreibweise: `Zahnarzt anrufen morgen 9:00 #gesundheit` setzt Erinnerung und Zuordnung, `Odoo absenden jeden Monatsletzten` einen Rhythmus.
- **Aufgabendetail** als Seitenpanel, alles inline editierbar, Unteraufgaben als Baum, Änderungsprotokoll unten.
- Mobil: Sichten als Tabs unten.
- Desktop: vollständig per Tastatur bedienbar.

**Bewusst nicht drin:** Dashboards, Whiteboard, Chat, Gantt, Kalenderansicht, mehrere Workspaces, Einstellungsseiten jenseits von Login und Tokens.

## 8. Umstieg von ClickUp (harter Schnitt)

**Import (`zunder-import`, ClickUp-REST-API mit persönlichem Token)**

1. **Probelauf:** Der Import liest Spaces, Ordner und Listen und schlägt eine Zuordnungsdatei vor (Liste → Bereich/Projekt, Status → neuer Workflow). Sie wird geprüft und korrigiert, bevor etwas geschrieben wird.
2. **Bericht:** Mengen je Bereich und Projekt, nicht zuordenbare Status, Aufgaben ohne Ziel.
3. **Import:** alle Aufgaben samt Unteraufgaben, auch geschlossene (als `done`/`dropped`), jeweils mit `clickup_id`.
4. **Komplettsicherung:** Roh-JSON-Export inklusive Zeiteinträgen in ein privates Backup außerhalb des Repos.

**Skill-Umstellung**

- Die Werkzeuge spiegeln die genutzten ClickUp-Aufrufe (Abschnitt 5).
- Status-Namen stehen in den Skills einmal zentral statt verstreut.
- Zeiteinträge ziehen auf Timing um.
- Die Umstellung passiert in einem eigenen Branch und wird gegen die echte Zunder-Instanz getestet.

**Weitere ClickUp-Clients**

- Die bestehende iOS/watchOS-Capture-App **Funke** schreibt heute direkt nach ClickUp und bricht beim harten Schnitt. Vor E3 wird entschieden: Task-Pfad auf die Zunder-Sync-API umhängen oder Funke durch die Tauri-App (E4) ablösen. Entschieden am 12.10.2026: umhängen (siehe [`umstieg.md`](../../umstieg.md#funke)).

**Ablauf am Umstiegstag**

1. ClickUp einfrieren (nichts Neues mehr anlegen).
2. Finaler Import.
3. Skill-Branch mergen, ClickUp-MCP aus den Skills entfernen.
4. Eine Woche Sicherheitsnetz mit Lesezugriff auf ClickUp, danach Kündigung.

Einen Rückweg nach ClickUp gibt es nicht. Das Sicherheitsnetz sind das Roh-Backup und die Woche Lesezugriff.

## 9. Qualität und Betrieb

**Tests**

- `zunder-core` testgetrieben. Property-Tests für den Sync: Dieselben Operationen in beliebiger Reihenfolge ergeben immer denselben Zustand.
- Server: Integrationstests gegen die HTTP-API.
- MCP: Vertragstests, die die Werkzeug-Schemas stabil halten.
- Import: Tests gegen aufgezeichnete, anonymisierte bzw. synthetische ClickUp-Antworten. Keine echten Daten im Repo.
- Web-UI: Playwright für die kritischen Abläufe (erfassen, Inbox abarbeiten, Board verschieben, Flamme starten). Das Tempo-Budget wird in der CI gemessen.

**CI (GitHub Actions):** `cargo fmt --check`, `cargo clippy -- -D warnings`, Tests, Container-Image nach GHCR.

**Betrieb:** ein Container hinter einem Reverse Proxy, Health-Endpoint, SQLite (WAL) mit nächtlichem Backup.

## 10. Etappen

| Bis | Etappe | Ergebnis |
|---|---|---|
| ~25.10.2026 | **E1 Fundament** | Kern, Sync, Server, Login, MCP-Grundwerkzeuge, Import-Probelauf |
| ~08.11.2026 | **E2 Oberfläche** | Web-UI mit allen Sichten, Timing-Brücke, MCP-Parität, Rhythmen (seit 2026-10-15 im MVP) |
| ~22.11.2026 | **E3 Umstieg** | Skill-Branch, finaler Import, Umschalten, eine Woche Sicherheitsnetz |
| danach | **E4 Apps** | Tauri Desktop + iOS/Android, offline-first, lokale Erinnerungen |

**Später, ohne Termin**

- Automatischer Vault-Abgleich (Stufe 2).
- Automatische Einordnung von Inbox-Aufgaben in Projekte über ein System-One-Modell (z. B. Jev oder ein offener Nachbau): typisierte Frage „Zu welchem Projekt gehört das?“, Antwort ist ein Projekt oder „nichts Passendes“ mit Konfidenz. Hinter einer Schnittstelle, austauschbar.
- ~~Wiederkehrende Aufgaben.~~ Ins MVP geholt (E2, Abschnitt 2 „Rhythmen“).

## 11. Entscheidungen und verworfene Alternativen

| Entscheidung | Verworfen | Grund |
|---|---|---|
| Rust-Kern + Tauri 2 + TypeScript-UI | Alles in Rust (Leptos/Dioxus) | Mobile-Reife weniger erprobt, Agenten schreiben TypeScript-UIs zuverlässiger, höheres Risiko für den Stichtag |
| Last-Writer-Wins pro Feld | CRDT-Bibliothek (Loro, Automerge) | Ein Nutzer, seltene Konflikte; Komplexität ohne Gewinn |
| SQLite | PostgreSQL | Ein Nutzer, triviale Backups, ein Container |
| Ein Status-Workflow | Status je Liste wie in ClickUp | Fest verdrahtete Status-Namen waren eine Fehlerquelle in den Skills |
| Kein eigenes Zeittracking | Zeittracking in Zunder | Doppelpflege mit Timing |
| Rhythmus als Feld der Aufgabe; der Server legt beim Abschluss genau eine Folgeinstanz an (2026-10-15) | RRULE (RFC 5545), vorab angelegte Instanzen, Folgeinstanz im Client | Deckt die gebrauchten Rhythmen ab (Monatsletzter, Wochentage, n Einheiten nach Erledigung), ohne RRULE-Komplexität; nur der Server erzeugt, deshalb keine Doppel durch offline abschließende Clients; eine Instanz statt vieler hält Sichten und Suche sauber |
| Geteilte Identität mit dem Vault | Vault führt die Struktur / Aufgaben als Markdown | Ordnerstruktur ändert sich regelmäßig; Markdown verträgt sich schlecht mit schneller Mobile-Erfassung |
| Eigenbau | Bestehende Self-hosted-Tools | Bewusste Entscheidung: Modi, Phönix-Querschnitt, Vault-Identität und Dev-Modus mit MCP passen in kein fertiges Tool ohne ähnlichen Anpassungsaufwand |

## 12. Risiken

- **Abbruch-Muster:** Frühere Todo-App-Anläufe sind eingeschlafen. Gegenmittel: echter Umstieg mit Stichtag statt Testprojekt, kritischer Pfad vor neuen Features.
- **Skill-Umstellung unterschätzt:** Sie steht als eigene Etappe auf dem kritischen Pfad (E3).
- **Sync-Fehler zerstören Vertrauen:** Property-Tests im Kern, idempotente Operationen, keine stillen Ablehnungen.
- **Mobile verzögert sich:** Nicht umstiegskritisch, weil ClickUp mobil nicht genutzt wird. Erinnerungen haben Web-Push als Fallback.
- **Hobby-Drift:** Alles außerhalb von E1–E3 wartet bis nach dem Umstieg.
