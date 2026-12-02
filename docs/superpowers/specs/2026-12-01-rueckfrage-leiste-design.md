# Rückfrage als Leiste „Wartet auf dich“

Stand: 2026-12-01 · Nachfolger der Spalte „Rückfrage“ aus a6d2eaa

## Absicht

Gewünscht war eine moderne, gut bedienbare Oberfläche für „ein Agent wartet auf mich“.
Gebaut wurde eine sechste Board-Spalte, die das Dev-Board breiter macht, auch wenn nichts
wartet. Eine Rückfrage ist aber kein Arbeitsschritt, sondern ein Zustand: Die Aufgabe ist in
Arbeit und wartet gerade auf menschliche Antwort. Sie soll auffallen, solange sie offen ist, und
sonst keinen Platz kosten. Beantworten geschieht meist im laufenden Chat des Agenten, also muss
der Weg dorthin ein Klick sein.

## Ziele

- Dev-Board wieder mit 5 Spalten: Offen · In Arbeit · Review · Blockiert · Erledigt.
- Leiste „Wartet auf dich“ über dem Board, nur sichtbar, wenn etwas wartet.
- Pro Rückfrage: Kurzfassung der Frage, Link zum laufenden Chat, Klick ins Detail.
- Agenten liefern beim Wechsel auf `feedback` eine Kurzfassung mit.

## Nicht-Ziele / Anti-Ziele

- Die Kurzfassung ersetzt nie die Frage: Die vollständige Frage bleibt der Kommentar (wie heute),
  im Detail und unter „Kommentare“ unverändert sichtbar.
- Kein Antwortfeld in der Leiste selbst; sie bleibt flach. Antworten im Chat oder im Detail
  (bestehendes `FeedbackPanel`).
- Status `feedback` bleibt im Datenmodell unverändert (Code, Dev-Regel, Rückgabe auf
  `in_progress`).

## Ansätze

1. **Eigene Felder an der Aufgabe** (`session_url`, `ask_summary`) – gewählt. Typisiert, vom
   Server erzwingbar, Muster wie `pr_url`; kostet eine Vertragsänderung in Kern, Web und MCP.
2. Konvention ohne Schema (Chat als `links`-Eintrag „Chat“, Kurzfassung als erste Zeile
   `**Kurz:** …` im Kommentar) – billig, aber nichts erzwingt es, die Oberfläche müsste raten.
3. Kurzfassung am Kommentar – hält Frage und Kurzfassung zusammen, ändert aber zusätzlich das
   Kommentar-Modell, ohne der Leiste etwas zu bringen.

## Entwurf

### Daten (Kern, Sync-Vertrag)

- `session_url: Option<String>` an der Aufgabe: http(s)-URL des laufenden Agenten-Chats (z. B.
  `https://claude.ai/code/session_…`). Bleibt über die Lebenszeit der Aufgabe stehen, ist also
  auch bei „In Arbeit“ nützlich.
- `ask_summary: Option<String>` an der Aufgabe: Kurzfassung der offenen Frage, eine Zeile,
  höchstens 120 Zeichen.
- Beide feldweise wie `pr_url` (Kern-Modell, Feldkonstanten, Builder, Validierung; Web
  `types.ts`, `model.ts`, `validate.ts`).
- Die Oberfläche zeigt `ask_summary` nur im Status `feedback`. Ein Leeren beim Verlassen ist nicht
  nötig, weil jeder neue Wechsel auf `feedback` über MCP eine frische Kurzfassung verlangt (s. u.).
  Setzt die Oberfläche selbst `feedback`, leert sie `ask_summary` im selben Schritt; die Leiste
  zeigt dann den Frage-Kommentar statt der Kurzfassung einer früheren Frage.

### MCP

- `update_task`: Felder `session_url` und `ask_summary`. Setzt der Aufruf `status: feedback` und
  war die Aufgabe noch nicht in `feedback`, ist `ask_summary` Pflicht im selben Aufruf; sonst
  Ablehnung mit deutscher Meldung („Rückfrage braucht eine Kurzfassung (ask_summary), die Frage
  selbst vorher als Kommentar“). Nichts wird geändert. `create_task` prüft die Kurzfassung nur,
  wenn die Aufgabe in einem Dev-Projekt landet; sonst kommt zuerst `dev_only`.
- `claim_task`: optionaler Parameter `session_url`.
- Server-Anleitung: Vor `feedback` die vollständige Frage als Kommentar, dann `update_task` mit
  `status: feedback` und `ask_summary`; `session_url` bei `claim_task` setzen, wenn der Agent eine
  teilbare Chat-URL hat. Snapshot `mcp_tools.json` nachziehen.

### Warten auf die Antwort (ohne Tokens, ohne festen Zugang)

Der Agent soll mitbekommen, dass die Antwort in Zunder kam, ohne dafür zu denken. Claude Code
weckt den Agenten, wenn ein Hintergrundbefehl endet; also wartet ein `curl` statt des Modells.
Ein dauerhafter API-Token ist dabei ausdrücklich unerwünscht.

- **Warte-Token pro Rückfrage:** Setzt `update_task` eine Aufgabe auf `feedback`, erzeugt der
  Server einen eng begrenzten Token und gibt ihn im Ergebnis zurück
  (`answer_wait: { url, token, expires_at, command }`).
  - Gilt nur für `GET /ask/v1/answer` und nur für genau diese Aufgabe (die Aufgabe ergibt sich
    aus dem Token), nur lesend. `/api` und `/mcp` nehmen ihn nie an, `/ask` nimmt weder API-Token
    noch Sitzung.
  - Gleitende Gültigkeit: 3 Std. ab letzter Verwendung, jede Anfrage verlängert; harte Obergrenze
    7 Tage ab Ausstellung.
  - Ungültig, sobald der Endpunkt die Antwort ausgeliefert hat, die Aufgabe gelöscht ist oder eine
    neue Rückfrage derselben Aufgabe einen neuen Token bekommt.
  - Rückweg bei verlorenem Token: `update_task` mit `status: feedback` auf einer Aufgabe, die schon
    in `feedback` ist, gibt einen neuen Token aus (ohne neue Kurzfassung) und macht den alten
    ungültig. Ebenso liefert eine Wiederholung von `create_task` mit `client_ref` (`existing:
    true`) einen neuen Token, solange die Aufgabe in `feedback` ist.
  - Gespeichert nur als Hash in eigener Tabelle `answer_tokens` (id, token_hash, user_id, task_id,
    created_at, expires_at, last_used_at, revoked_at); taucht in keiner Token-Liste der
    Einstellungen auf. Die periodische Wartung (mit dem Backup) löscht Zeilen, die seit mehr als
    einem Tag abgelaufen oder entwertet sind.
- **Endpunkt** `GET /ask/v1/answer?wait=<s>` (Bearer = Warte-Token; Wartezeit höchstens und
  standardmäßig 300 s, damit Proxys die Verbindung nicht kappen): hält die Anfrage über den
  vorhandenen Änderungs-Broadcast (`app.subscribe()`) offen, bis die Aufgabe `feedback` verlässt;
  endet beim Herunterfahren wie `/api/sync/events`. Er liegt außerhalb von `/api` (wie
  `/intake`), weil `/api` nur API-Token und Sitzungen kennt.
  - `200` mit `{ status, answer: [Kommentare des Menschen nach der Frage] }`.
  - `204` bei Ablauf der Wartezeit ohne Änderung.
  - `410` bei abgelaufenem/verbrauchtem Token oder gelöschter Aufgabe, auch mitten im Warten:
    Nach jedem Aufwachen prüft der Endpunkt (lesend), ob der Token noch aktiv ist; stellt eine
    neue Rückfrage einen neuen Token aus, weckt der Server die wartenden Anfragen eigens, auch
    wenn sich an der Aufgabe nichts geändert hat. `401` sonst. Die Meldung
    beim Token nennt den Rückweg: „Warte-Token abgelaufen oder Antwort schon ausgeliefert – Antwort
    mit get_task lesen; einen neuen Token gibt update_task mit status: feedback.“
- **`command`** ist eine fertige Shell-Schleife (curl), die der Agent im Hintergrund startet und
  dann seinen Zug beendet: `204` fragt sofort neu, `200` gibt die Antwort aus und endet; nur bei
  Netzfehler (`000`), `408`, `429` und `5xx` wartet sie 15 s und versucht es wieder. Jeder andere
  Code (`410`, `401`, `404`, …) beendet sie mit Code und Antwortkörper, damit der Agent aufwacht
  und ihn liest. Die MCP-Anleitung sagt das so, samt Rückweg bei `410`.
- Voraussetzung in Cloud-Umgebungen: Der Zunder-Host steht in den erlaubten Hosts. Ein Secret ist
  nicht nötig.
- Grenzen: Hintergrundbefehle laufen höchstens 2 Std.; danach wacht der Agent kurz auf und startet
  die Schleife neu (gleicher Token, durch die Nutzung verlängert). Ob eine Sitzung, in der nur ein
  Hintergrundbefehl wartet, als inaktiv abgeräumt wird, ist offen und wird im Betrieb geprüft;
  der Chat-Link bleibt der Rückweg.
- Der Token steht im Verlauf des Agenten. Das ist wegen des engen Zuschnitts (eine Aufgabe, nur
  lesen, läuft ab) akzeptiert.

Verworfen: Push aus Zunder per `claude -p --cloud` (bräuchte einen claude.ai-Login auf dem
Server), Check-ins des Agenten per Zeitplan (kosten Tokens), fester API-Token als Netzwerk-Secret
(dauerhafter Vollzugang).

### Board

- `boardStatuses(dev)` ohne `feedback`; Rückfrage-Karten liegen in „In Arbeit“, mit Marker
  (Akzent, kleines „Rückfrage“-Etikett). Kein Zitat mehr auf der Karte, das übernimmt die Leiste.
- Umsortieren innerhalb „In Arbeit“ lässt `feedback` stehen (sonst würde Ziehen die Aufgabe
  unbemerkt zurückgeben). Ziehen in eine andere Spalte setzt deren Status wie gewohnt.
- Elternkarte zeigt weiter „Rückfrage in …“, wenn eine Unteraufgabe wartet.
- Die Sonderbreite der leeren Rückfrage-Spalte entfällt.

### Leiste „Wartet auf dich“

- Über dem Board in Projekt-Board (`Structure.tsx`) und Dev-Ansicht (`Other.tsx`); Umfang = alle
  Aufgaben im Bereich des Boards mit Status `feedback`, Unteraufgaben eingeschlossen.
- Nicht da, wenn nichts wartet.
- Eintrag: Kennung (ZUN-12), Kurzfassung (Ersatz: Auszug des Frage-Kommentars wie heute
  `cardExcerpt`, einzeilig; ohne Kommentar „Wartet auf dich“), in der Dev-Ansicht der
  Projektname, Alter („seit 2 Std.“), Knopf „Chat ↗“ (neuer Tab), wenn eine `session_url` da
  ist; sonst nicht vorhanden. Bei Unteraufgaben ohne eigene URL gilt die nächste Vorfahrin mit
  URL.
- Klick auf den Eintrag öffnet das Detail (mit `FeedbackPanel`). Beantwortete, noch nicht
  zurückgegebene Rückfragen wirken ruhiger (wie heute auf der Karte).
- Älteste zuerst. Ab 4 Einträgen klappt die Leiste auf 3 + „n weitere“ zusammen.
- Mobil: Einträge untereinander, „Chat ↗“ als Symbolknopf.

### Detail

- `FeedbackPanel` zeigt die Kurzfassung als Überschrift, darunter wie bisher die Frage (Auszug)
  und „Ganze Frage in den Kommentaren“.
- Neuer Knopf „Im Chat antworten ↗“ neben den bestehenden Aktionen, wenn eine URL da ist.
- `session_url` im Dev-Bereich des Details (wie Branch/PR), editierbar.

### Doku und Tests

- `docs/umstieg.md`, Haupt-Spec, MCP-Anleitung.
- Kern: Validierung der neuen Felder. Server: Ablehnung ohne `ask_summary`, Annahme mit;
  Warte-Token (Zuschnitt auf Aufgabe und Endpunkt, Verlängerung, Obergrenze, Entwertung nach
  Auslieferung und bei neuer Rückfrage) und Endpunkt (200/204/410/401, Antwort kommt während
  einer wartenden Anfrage).
- Web: Unit-Tests für Auswahl und Sortierung der Leiste und den URL-Ersatz über Vorfahren;
  E2E `feedback.spec.ts` und `board.spec.ts` auf Leiste und 5 Spalten umstellen.

## Dem Umsetzer überlassen

Genaues Aussehen (Farben, Abstände) im bestehenden Stil; Name der Komponente; ob Alter aus
`status_hlc` oder Kommentarzeit kommt.
