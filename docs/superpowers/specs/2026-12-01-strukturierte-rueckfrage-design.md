# Strukturierte Rückfrage

Stand: 2026-12-01 · baut auf `2026-12-01-rueckfrage-leiste-design.md` auf

## Absicht

Eine Rückfrage kommt heute als Textblock, darunter ein leeres Antwortfeld und vier gleichwertige
Knöpfe. Der Mensch muss alles lesen, herausfinden, was eigentlich gefragt ist, und die Antwort
selbst formulieren. Gewünscht ist ein Frage-Dialog wie in Claude Code: konkrete Fragen mit
Antwortmöglichkeiten, eine empfohlen, Freitext nur wenn nötig, ein Klick zum Antworten.

## Ziele

- Agenten stellen Rückfragen strukturiert: Fragen, Optionen mit kurzer Erklärung, Empfehlung.
- Freigaben von Entwürfen: der Entwurf ist in Zunder lesbar, eigene Entscheidungen des Agenten
  sind einzeln abnickbar, am Ende „Freigeben“ oder „Änderungen anfordern“.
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
  Zusätzlich im selben Objekt, für **Freigaben** (Anlass: Rückfrage „Entwurf … freigeben“ mit
  einem Pfad im Container des Agenten und vier Entscheidungen in einem Satz – nicht bedienbar):
  ```json
  { "kind": "approval",                       // "questions" (Standard) | "approval"
    "document": { "title": "ADR-0129 Freigaben je Server",
                  "markdown": "# …",           // der Entwurf selbst, ≤ 200 000 Zeichen
                  "url": null },               // oder/zusätzlich ein erreichbarer http(s)-Link
    "decisions": [ { "text": "Ablehnung wird gemerkt" }, … ],   // 0–12, je ≤ 300 Zeichen
    "notes": [ "HUEL-02 läuft unabhängig davon schon." ] }      // 0–6 Hinweise, je ≤ 300
  ```
  `document` ist bei `approval` Pflicht (`markdown` oder `url`), bei `questions` optional; `questions`
  ist bei `approval` optional (zusätzliche echte Fragen), bei `questions` Pflicht.
- `answers` (am Antwort-Kommentar):
  ```json
  { "ask_comment_id": "<id>",
    "answers": [ { "selected": ["SQLite"], "other": null } ] }   // je Frage, gleiche Reihenfolge
  ```
  `selected` enthält Labels der Frage (bei `multi: false` höchstens eins), `other` ist Freitext
  (≤ 2000 Zeichen); je Antwort mindestens eins von beiden.
  Bei Freigaben zusätzlich `"verdict": "approved" | "changes"` und
  `"decisions": [ { "ok": true }, { "ok": false, "note": "…" } ]` (gleiche Reihenfolge, `note`
  ≤ 2000 Zeichen, bei `ok: false` Pflicht) sowie optional `"note"` (Gesamtanmerkung, ≤ 2000).
  `verdict: "approved"` verlangt alle Entscheidungen `ok: true`.
- Validierung als eigene Shapes in Rust und Web, mit gemeinsamen Testvektoren.

### MCP

- `update_task` / `create_task` beim Eintritt in `feedback` nehmen zusätzlich `questions` (Format
  wie oben) und `context` (Markdown, optional: Begründung, Hintergrund), für Freigaben
  `approval: { document, decisions, notes }` (statt oder neben `questions`).
- Mit `questions` oder `approval` schreibt der Server im selben Commit den Frage-Kommentar (Autor wie bei
  `add_comment`): Feld `ask` plus lesbarer Markdown-Text (Kontext, dann die Fragen nummeriert mit
  Optionen, Empfehlung markiert). Ein vorheriges `add_comment` ist dann nicht nötig.
- `ask_summary` ist mit `questions` optional; fehlt es, setzt der Server die erste Frage
  (gekürzt auf 120 Zeichen). Ohne `questions` gilt die bisherige Regel (Kurzfassung Pflicht,
  Frage vorher als Kommentar).
- Anleitung: strukturierte Rückfrage bevorzugen, sobald es greifbare Optionen gibt; Entwürfe zur
  Freigabe immer mit `approval` und dem Entwurf als `document.markdown` (nie nur ein lokaler
  Pfad), eigene Entscheidungen einzeln als `decisions`, reine Hinweise als `notes`.
- `GET /ask/v1/answer` liefert in `answer[]` je Kommentar zusätzlich `answers` (strukturiert), wenn
  vorhanden; `get_task`/Kommentar-Ansichten zeigen `ask`/`answers` ebenfalls, den Entwurf einer
  Freigabe dort aber nur als Länge (`ask.document.markdown_chars` statt `markdown`): Der Agent hat
  ihn geschrieben, und jede Runde kostete sonst den ganzen Entwurf. Sync und Web bekommen ihn voll.
- Lesbarer Kommentartext: `question`, `header`, `label`, `description`, Entscheidungen, Hinweise
  und Titel stehen je auf einer Zeile (Zeilenumbrüche werden zu Leerzeichen), damit kein Umbruch
  den Fettdruck oder den Listeneintrag bricht; ebenso in der lesbaren Antwort des Web.
- `410` und Anleitung: Einen neuen Warte-Token gibt `update_task` mit `status: feedback` ohne
  `questions`/`approval` (sonst entsteht eine zweite Frage).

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
  ⌘/Strg+Enter löst ihn aus; ein bloßes Enter auf einer Option sendet nicht (sonst schickte ein
  Tastendruck die vorausgewählte Empfehlung), Leertaste und Pfeile wählen wie gewohnt.
- Ein späterer Kommentar des Agenten ohne `ask` (Nachtrag) verdrängt das Formular nicht: Solange
  keine Antwort dazwischen liegt, bleibt die strukturierte Frage davor im Panel; der Nachtrag steht
  unter „Kommentare“.
- Beantwortet, aber noch nicht zurückgegeben (Zustand „Beantwortet, noch nicht zurückgegeben“):
  statt des Formulars die Antwort kurz und lesbar, **Zurückgeben** (auf „In Arbeit“) als
  Hauptknopf und „Erneut antworten“ als leiser Textlink, der das Formular zeigt. Gilt auch für
  Alt-Rückfragen.
- „Chat ↗“ wandert als kleiner Link in den Kopf. „Nur kommentieren“ entfällt (dafür gibt es die
  Kommentare darunter); „Ohne Antwort zurückgeben“ bleibt als unauffälliger Textlink.
- Begründung (`context`) eingeklappt; der lesbare Kommentartext bleibt unter „Kommentare“.
- Ohne `ask` (Alt-Rückfragen): Frage als Text, ein Antwortfeld, ein Knopf „Antworten“ und
  derselbe Textlink – also auch hier nur noch eine Hauptaktion.
- Mobil: Optionen untereinander, Tippfläche ≥ 44 px.

### Freigabe-Panel (`kind: "approval"`)

```
┌ Entwurf freigeben · Freigaben je Server (HUEL-03)        Chat ↗ ┐
│ 📄 Entwurf lesen  (ADR-0129)                                      │
│ Entscheidungen des Agenten                    passt   ändern      │
│  Ablehnung wird gemerkt                         ◉       ○         │
│  Update mit mehreren Servern: je Server fragen  ○       ◉ ✎ …     │
│ ℹ HUEL-02 läuft unabhängig davon schon.                           │
│        [ Freigeben ]   [ Änderungen anfordern ]                   │
└───────────────────────────────────────────────────────────────────┘
```

- „Entwurf lesen“ öffnet den Markdown-Entwurf in einer Lese-Ansicht in Zunder (Modal bzw. mobil
  Vollbild, gerendert wie Beschreibungen); bei `url` zusätzlich/alternativ „öffnen ↗“.
- Jede Entscheidung: „passt“ (vorausgewählt) / „ändern“ mit Anmerkungsfeld (Pflicht bei
  „ändern“). Hinweise klein darunter. Optional zusätzliche Fragen wie im Frage-Panel.
- **Freigeben** ist nur aktiv, wenn alle Entscheidungen „passt“ sind (und Fragen beantwortet);
  **Änderungen anfordern** braucht mindestens eine „ändern“-Entscheidung oder eine
  Gesamtanmerkung (Feld „Anmerkung …“ erscheint dann). Beide schreiben den Antwort-Kommentar
  (lesbar: „Freigegeben“ bzw. „Änderungen angefordert“ plus Liste) und setzen `in_progress`.

### Leiste

Überschrift wie bisher `ask_summary`; ohne Kurzfassung die erste strukturierte Frage, sonst die
erste Zeile des Kommentars.

### Doku und Tests

- Kern/Web: Shapes `ask`/`answers` mit Grenzwerten (gemeinsame Vektoren).
- Server: `update_task`/`create_task` mit `questions` schreibt Kommentar und Kurzfassung atomar;
  ungültige `questions` → Ablehnung ohne Änderung; `/ask/v1/answer` liefert `answers`.
- Web: Unit-Tests für Antwort-Aufbau (lesbarer Text + `answers`) und Vollständigkeit;
  E2E: strukturierte Rückfrage beantworten (Empfehlung vorausgewählt, eigene Antwort, multi),
  Freigabe (Entwurf lesen, freigeben; eine Entscheidung ändern → Änderungen anfordern),
  Alt-Rückfrage weiterhin beantwortbar.
- `docs/umstieg.md`: Ablauf mit `questions`.

## Dem Umsetzer überlassen

Genaues Aussehen im bestehenden Stil; Name der Komponente; Formulierung des lesbaren Kommentartexts.
