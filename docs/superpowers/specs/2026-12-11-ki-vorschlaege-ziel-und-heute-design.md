# KI-Vorschläge für Ziel-Zuordnung und Heute: begründet statt geraten – Design

- **Datum:** 2026-12-11
- **Status:** freigegeben (11.12.2026)
- **Aufgabe:** ZUN-62 (Nachzug aus ZUN-58)
- **Bezug:** [Ziele, Heute, Logbuch](2026-11-23-ziele-heute-logbuch-design.md), Jev-Pilot (`crates/zunder-server/src/suggest.rs`, ZUN-52/53/55)

## 1. Warum

In Stufe 1 ordnet Claude Aufgaben über MCP ein Ziel zu (`update_task` mit `goal_id`) und legt die Tagesreihenfolge fest (`plan_day`). Beides geht direkt ins Modell und hinterlässt keine Spur: Niemand sieht, warum Claude etwas so entschieden hat, wie sicher es war und wie oft Ruben es nachher korrigiert. Ob Claude gut zuordnet, bleibt damit eine Frage des Gefühls.

Ruben will KI in Zunder, „aber so, dass sie nicht nur rät“. Dieser Entwurf macht aus jeder Entscheidung von Claude einen **Vorschlag mit Begründung und Sicherheit**, den Zunder protokolliert, ab einer Schwelle selbst übernimmt und an Rubens späteren Werten misst.

## 2. Entscheidungen aus dem Brainstorming (11.12.2026)

| Frage | Antwort |
|---|---|
| Wofür? | Ziel-Zuordnung neuer Aufgaben **und** Tagesreihenfolge (Heute) |
| Wer schlägt vor? | Claude per MCP, aber protokolliert (nicht Jev) |
| Übernahme | Automatisch ab Schwelle, darunter nur Vorschlag |
| Zeitpunkt | Jetzt entwerfen, Schwellen später an Zahlen anpassen (Jev-Auswertung ZUN-55 läuft getrennt) |

## 3. Ziele, Nicht-Ziele, Gegen-Ziele

**Ziele**

1. Jede Ziel-Zuordnung und jede Tagesplanung von Claude trägt eine **Sicherheit** (0–1) und eine **Begründung** (ein Satz), und beide sind in der Oberfläche sichtbar.
2. Claude darf **„unklar“** sagen. Dann setzt Zunder nichts und zeigt nur die Begründung.
3. Zunder übernimmt einen Vorschlag nur, wenn die Sicherheit die **Schwelle** erreicht. Darunter bleibt er ein stiller Vorschlag, den Ruben mit einem Tipp übernimmt.
4. Die **Folgequote** je Frage und je Sicherheitsstufe ist in den Einstellungen ablesbar, nach demselben Muster wie bei Jev (`Tally`, `THRESHOLDS`). Daran wird die Schwelle eingestellt.

**Nicht-Ziele**

- Zunder ruft selbst kein Sprachmodell auf. Claude bleibt außen und spricht über MCP. Kein API-Schlüssel, keine Tokenkosten im Server.
- Jev bekommt keine Ziel-Frage. Jev bleibt bei Gewicht, Für wen und Stelle. Ob Jev bleibt, entscheidet ZUN-55.
- Keine Verbesserung von Claude über die Zeit (Lernen, Prompt-Tuning aus Korrekturen). Zuerst messen.
- Keine Vorschläge für Uhrzeiten oder Dauern.

**Gegen-Ziele** (gescheitert, wenn eines davon auftritt):

- Pflegeaufwand für Ruben: Vorschläge unter der Schwelle drängen sich nicht auf. Es gibt keine Zähler, keine Badges und keine Pflicht zu bestätigen.
- Eine Zahl ohne Begründung: Jeder Vorschlag ohne Begründung wird abgelehnt.
- Selbstbewertung: Was Zunder automatisch übernommen hat und Ruben nicht anfasst, zählt nicht als „gefolgt“ (wie `auto_set` bei Jev).

## 4. Verhalten

### 4.1 Ziel-Zuordnung

Claude ruft das neue MCP-Werkzeug **`suggest_goal`** auf:

| Parameter | Inhalt |
|---|---|
| `task_id` | ID oder Kennung |
| `goal_id` | ID eines aktiven Ziels, `"none"` (gehört zu keinem Ziel) oder `"unclear"` |
| `confidence` | Zahl 0–1, Pflicht außer bei `unclear` |
| `reason` | ein Satz, Pflicht, höchstens 300 Zeichen |
| `agent` | wie bei `claim_task` |

Der Server
1. speichert den Vorschlag (5.1),
2. setzt `goal_id`, wenn das Feld **leer** ist, der Vorschlag ein Ziel nennt und `confidence ≥ Schwelle` gilt. Er markiert ihn dann als `auto`,
3. überschreibt nie ein gesetztes `goal_id`. Ein Vorschlag für ein Feld, das schon belegt ist, wird nur gespeichert und zählt für die Folgequote,
4. liefert den Vorschlag mit `applied: true|false` zurück.

`update_task` mit `goal_id` bleibt für Ruben und Ausnahmen erhalten. Die MCP-Anweisungen sagen Claude: Ziele immer über `suggest_goal`, nie direkt.

**Auslöser:** wie heute, wenn Claude ohnehin läuft (`/tages-planung`, Reviews, Erfassen). `filter_tasks` mit `goal_id: "none"` findet Lücken. Zunder fordert nichts an.

### 4.2 Tagesreihenfolge

`plan_day` nimmt zusätzlich zu `task_ids` die Form `entries` an: geordnete Einträge `{task_id, confidence, reason}`. `task_ids` bleibt für Aufrufe ohne Protokoll (Ruben, ältere Skills) und wird nicht gemessen.

Mit `entries` gilt:
- Einträge mit `confidence ≥ Schwelle` werden wie bisher geplant (`planned_on`, `day_rank`), in dieser Reihenfolge.
- Einträge darunter werden **nicht** geplant. Sie stehen unter der Heute-Liste als eingeklappter Block „Vorschläge“ mit Begründung. Ein Tipp hängt sie hinten an.
- Die Regel „der Aufruf bestimmt den ganzen Tag“ (Stufe 1) bleibt: Liegengebliebenes, das nicht in `entries` steht, fällt heraus.

### 4.3 Oberfläche

- **Aufgabendetail:** unter dem Ziel ein leiser Hinweis „Claude: <Begründung> (sicher 0,8)“. Bei automatisch gesetztem Ziel steht „automatisch gesetzt“ dabei. Ein Tipp auf den Vorschlag übernimmt ihn, wenn das Feld leer ist.
- **Heute:** In der Reihenfolge zeigt jeder Eintrag die Begründung erst nach einem Tipp (kein zusätzlicher Text in der Liste). Darunter der eingeklappte Block „Vorschläge“.
- **Einstellungen → Vorschläge** (der bisherige Jev-Bereich wird umbenannt): Schwelle je Frage (`ki.goal_min_confidence`, `ki.day_min_confidence`, Standard 0,9) und Folgequote je Stufe für „Ziel“ und „Heute“, neben den Jev-Zahlen.

## 5. Technik

### 5.1 Speicher

Eigene Tabelle statt `suggestions`: Die ist an Jev gebunden und hat einen Eintrag je Aufgabe. Claude schlägt öfter vor (jeden Tag neu für Heute).

```sql
CREATE TABLE IF NOT EXISTS claude_proposals (
    id          TEXT PRIMARY KEY,
    kind        TEXT    NOT NULL,          -- 'goal' | 'day'
    task_id     TEXT    NOT NULL,
    day         TEXT,                      -- nur 'day': JJJJ-MM-TT
    value       TEXT,                      -- goal: Ziel-ID | 'none'; day: Rang; NULL = unklar
    confidence  REAL,
    reason      TEXT    NOT NULL,
    agent       TEXT    NOT NULL,
    auto        INTEGER NOT NULL,          -- 1 = Zunder hat übernommen
    created_at  INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS claude_proposals_task ON claude_proposals (task_id, kind);
```

Nur der Server kennt die Tabelle. Sie wird nicht synchronisiert. Die Oberfläche holt Vorschläge über `GET /api/tasks/{id}/proposals` und `GET /api/today/proposals?date=`, wie Jev über `/suggestion`. Offline gibt es keinen Hinweis, das Modell bleibt vollständig.

### 5.2 Folgequote

Abgeleitet wie bei Jev, ohne Extra-Klick:

- **Ziel:** Gilt der letzte Vorschlag je Aufgabe, und hat die Aufgabe heute ein `goal_id` (oder wurde sie geschlossen), zählt sie als entschieden. Gefolgt heißt: Das effektive Ziel ist gleich dem Vorschlag (`none` = kein Ziel). Automatisch gesetzte Vorschläge zählen getrennt (`auto_set`, `auto_changed`, falls Ruben sie später ändert).
- **Heute:** je Tag und Aufgabe, ausgewertet am Folgetag. Ein geplanter Eintrag gilt als gefolgt, wenn er am Tag geplant blieb und erledigt oder bearbeitet wurde (Flamme). Herausgenommen oder nach hinten geschoben zählt als nicht gefolgt. Ein Vorschlag unter der Schwelle gilt als gefolgt, wenn Ruben ihn angehängt hat.
- Je Stufe (`THRESHOLDS` = 0, 0,5 … 0,9) dieselbe Tabelle wie bei Jev. Die Kalibrierung ist also direkt ablesbar: Liegt die Folgequote bei „sicher ≥ 0,9“ nur bei 60 %, ist Claude zu selbstsicher, und die Schwelle steigt oder die Auto-Übernahme geht aus (Schwelle 1,0).

Wiederverwendet werden `Tally`/`ThresholdTally` aus `suggest.rs`. Sie wandern in ein gemeinsames Modul, Jev bleibt unverändert.

### 5.3 MCP

- Neu: `suggest_goal` (4.1).
- `plan_day`: `entries` als Alternative zu `task_ids`. Beide zugleich werden abgelehnt.
- `get_task` zeigt den letzten Ziel-Vorschlag (`goal_proposal`: Wert, Sicherheit, Begründung, auto).
- Die Server-Anweisungen erklären: Sicherheit ehrlich angeben, „unclear“ ist erlaubt und erwünscht, Begründung nennt den Bezug (z. B. „Titel nennt Steuer, Ziel Finanzen Q1“).

## 6. Bauweg

| Weg | Inhalt | Abwägung |
|---|---|---|
| **A. Protokoll am Server, Claude außen (vorgeschlagen)** | Wie oben | Klein, kein Modellumbau, keine Kosten. Die Sicherheit kommt von Claude selbst und ist am Anfang unkalibriert. Genau das misst die Folgequote. |
| B. Zunder fragt Claude per API | Server ruft die Claude-API bei neuen Aufgaben | Ruben hat sich gegen einen eingebauten Aufruf entschieden („Claude per MCP“). Schlüssel und Kosten im Server. |
| C. Jev mit Ziel-Frage | Ziele als vierte Jev-Frage | Kalibrierte Wahrscheinlichkeit, aber keine Begründung. Ziel-Namen gehen an TypeSafe. Ruben hat das nicht gewählt. |

## 7. Tests

- `suggest_goal`: setzt nur bei leerem Feld und Sicherheit ≥ Schwelle, überschreibt nie, lehnt fehlende Begründung und unbekannte oder geschlossene Ziele ab, `unclear` setzt nichts.
- `plan_day` mit `entries`: Aufteilung an der Schwelle, Ablehnung von `entries` und `task_ids` zugleich, die Regel „ganzer Tag“ gilt unverändert.
- Folgequote: gefolgt, nicht gefolgt, auto unverändert, auto geändert, je Stufe; Heute über einen Tageswechsel.
- Oberfläche: Hinweis im Detail, Block „Vorschläge“ unter Heute, Übernahme per Tipp.

## 8. Offen für die Umsetzung

- Wann die Heute-Folgequote abgeschlossen wird (Mitternacht in der Zeitzone des Servers wie `planning::today_list`).
- Ob Vorschläge nach 90 Tagen gelöscht werden. Vorschlag: nein, die Tabelle bleibt klein.
