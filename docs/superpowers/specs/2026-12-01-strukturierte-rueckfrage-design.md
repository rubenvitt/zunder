# Strukturierte Rückfrage

Stand: 2026-12-01 · baut auf `2026-12-01-rueckfrage-leiste-design.md` auf

## Absicht

Eine Rückfrage kommt heute als Textblock, darunter ein leeres Antwortfeld und vier gleichwertige
Knöpfe. Der Mensch muss alles lesen, herausfinden, was eigentlich gefragt ist, und die Antwort
selbst formulieren. Gewünscht ist ein Frage-Dialog wie in Claude Code: konkrete Fragen mit
Antwortmöglichkeiten, eine empfohlen, Freitext nur wenn nötig, ein Klick zum Antworten.

## Ziele

- Agenten stellen Rückfragen strukturiert: Fragen, Optionen mit kurzer Erklärung, Empfehlung.
- Das Detail zeigt daraus ein Formular; Antworten ist ein Knopf.
- Frage und Antwort bleiben als Kommentare im Verlauf nachvollziehbar, lesbar für jeden Client.
- Der wartende Agent bekommt die Antwort strukturiert zurück.

## Nicht-Ziele / Anti-Ziele

- Kein neues Bedienkonzept für Leiste oder Board (bleibt wie in #83).
- Kein Zwang: Rückfragen ohne Struktur (alte Agenten, alte Aufgaben) funktionieren weiter als Text.
- Die lange Begründung des Agenten verschwindet nicht, sie ist nur eingeklappt.

## Ansätze

1. **Struktur am Frage-Kommentar** (Felder `ask` und `answers`) – gewählt. Jede Runde bleibt im
   Verlauf, Frage und Antwort gehören zusammen; kostet zwei Kommentar-Felder im Sync-Vertrag.
2. Feld `ask` an der Aufgabe – einfacher für Leiste und Detail, aber jede Runde überschreibt die
   vorige; im Verlauf bliebe nur Text.
3. JSON-Block im Kommentartext – keine Schemaänderung, aber andere Clients zeigen Rohdaten, und
   der Text wird zum Datenträger.

## Entwurf

### Daten (Kern + Web, Sync-Vertrag)

Neue optionale Kommentar-Felder:

- `ask` (am Frage-Kommentar):
  ```json
  { "questions": [
      { "header": "Backend",               // kurz, ≤ 24 Zeichen, optional
        "question": "Welches Backend für den Cache?",   // ≤ 300 Zeichen
        "options": [ { "label": "SQLite", "description": "liegt schon im Projekt" },
                     { "label": "Postgres", "description": "skaliert, braucht Container" } ],
        "recommended": 0,                  // Index, optional
        "multi": false } ] }
  ```
  1–4 Fragen, je 2–6 Optionen; `label` ≤ 60, `description` ≤ 200 Zeichen; Labels je Frage
  eindeutig. Freitext („Eigene Antwort“) ist immer möglich und wird nicht als Option geführt.
- `answers` (am Antwort-Kommentar):
  ```json
  { "ask_comment_id": "<id>",
    "answers": [ { "selected": ["SQLite"], "other": null } ] }   // je Frage, gleiche Reihenfolge
  ```
  `selected` enthält Labels der Frage (bei `multi: false` höchstens eins), `other` ist Freitext
  (≤ 2000 Zeichen); je Antwort mindestens eins von beiden.
- Validierung als eigene Shapes in Rust und Web, mit gemeinsamen Testvektoren.

### MCP

- `update_task` / `create_task` beim Eintritt in `feedback` nehmen zusätzlich `questions` (Format
  wie oben) und `context` (Markdown, optional: Begründung, Hintergrund).
- Mit `questions` schreibt der Server im selben Commit den Frage-Kommentar (Autor wie bei
  `add_comment`): Feld `ask` plus lesbarer Markdown-Text (Kontext, dann die Fragen nummeriert mit
  Optionen, Empfehlung markiert). Ein vorheriges `add_comment` ist dann nicht nötig.
- `ask_summary` ist mit `questions` optional; fehlt es, setzt der Server die erste Frage
  (gekürzt auf 120 Zeichen). Ohne `questions` gilt die bisherige Regel (Kurzfassung Pflicht,
  Frage vorher als Kommentar).
- Anleitung: strukturierte Rückfrage bevorzugen, sobald es greifbare Optionen gibt.
- `GET /ask/v1/answer` liefert in `answer[]` je Kommentar zusätzlich `answers` (strukturiert), wenn
  vorhanden; `get_task`/Kommentar-Ansichten zeigen `ask`/`answers` ebenfalls.

### Detail-Panel (Rückfrage)

Ersetzt das bisherige `FeedbackPanel`, wenn der jüngste Frage-Kommentar ein `ask` trägt:

```
┌ ◉ Postgres oder SQLite für den Cache?              Chat ↗ ┐
│   claude-code · vor 5 Min.                                 │
│ 1/2  Welches Backend für den Cache?                        │
│   ◉ SQLite  (empfohlen)   liegt schon im Projekt           │
│   ○ Postgres              skaliert, braucht Container      │
│   ○ Eigene Antwort …                                       │
│ 2/2  Alte Einträge migrieren?                              │
│   ○ Ja   ○ Nein   ○ Eigene Antwort …                       │
│ ▸ Begründung des Agenten                                   │
│                                   [ Antworten ]            │
│ Schon im Chat beantwortet? Ohne Antwort zurückgeben        │
└────────────────────────────────────────────────────────────┘
```

- Radio bei `multi: false`, Checkboxen bei `multi: true`; die empfohlene Option ist vorausgewählt
  und markiert. „Eigene Antwort …“ blendet ein Textfeld ein (bei `multi` zusätzlich zur Auswahl).
- Ein Knopf **Antworten**: schreibt den Antwort-Kommentar (lesbar: „**Backend:** SQLite“ je Zeile,
  plus `answers`) und setzt `in_progress` in einem Push. Aktiv, sobald jede Frage beantwortet ist.
  ⌘/Strg+Enter löst ihn aus.
- „Chat ↗“ wandert als kleiner Link in den Kopf. „Nur kommentieren“ entfällt (dafür gibt es die
  Kommentare darunter); „Ohne Antwort zurückgeben“ bleibt als unauffälliger Textlink.
- Begründung (`context`) eingeklappt; der lesbare Kommentartext bleibt unter „Kommentare“.
- Ohne `ask` (Alt-Rückfragen): Frage als Text, ein Antwortfeld, ein Knopf „Antworten“ und
  derselbe Textlink – also auch hier nur noch eine Hauptaktion.
- Mobil: Optionen untereinander, Tippfläche ≥ 44 px.

### Leiste

Überschrift wie bisher `ask_summary`; ohne Kurzfassung die erste strukturierte Frage, sonst die
erste Zeile des Kommentars.

### Doku und Tests

- Kern/Web: Shapes `ask`/`answers` mit Grenzwerten (gemeinsame Vektoren).
- Server: `update_task`/`create_task` mit `questions` schreibt Kommentar und Kurzfassung atomar;
  ungültige `questions` → Ablehnung ohne Änderung; `/ask/v1/answer` liefert `answers`.
- Web: Unit-Tests für Antwort-Aufbau (lesbarer Text + `answers`) und Vollständigkeit;
  E2E: strukturierte Rückfrage beantworten (Empfehlung vorausgewählt, eigene Antwort, multi),
  Alt-Rückfrage weiterhin beantwortbar.
- `docs/umstieg.md`: Ablauf mit `questions`.

## Dem Umsetzer überlassen

Genaues Aussehen im bestehenden Stil; Name der Komponente; Formulierung des lesbaren Kommentartexts.
