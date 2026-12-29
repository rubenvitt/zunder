# Betrieb

Wie Zunder auf dem eigenen Server läuft: Container, Konfiguration, Login, Tokens, MCP, Backups und Updates. Verbindlich für Schnittstellen und Variablen ist der [Implementierungsvertrag](superpowers/plans/2026-10-11-zunder-implementation.md), Abschnitt 3.

## Überblick

- **Ein Container** `ghcr.io/rubenvitt/zunder` (amd64 und arm64) enthält `zunder-server`, die gebaute Web-UI und `zunder-import`.
- **Daten** liegen unter `/data`, auf dem Server gemountet aus `~/server/zunder/data`: SQLite-Datenbank `zunder.db` (WAL-Modus) und nächtliche Backups in `/data/backups/`.
- **Port** 8080 im Container, nach außen nur über Traefik (keine Port-Mappings).
- **Login** über Pocket-ID (OIDC), für Agenten und MCP gibt es API-Tokens.
- **Stack-Dateien** liegen in [`deploy/`](../deploy): `compose.yaml`, `.env.example` (Vorlage) und `generate-secrets.sh`. Auf dem Server liegen sie unter `~/server/zunder/` und werden von Hand mit `docker compose` betrieben (kein Portainer).
- **Server** ist `r-server` (Hetzner, amd64); Traefik hängt am externen Netzwerk `proxy`, Entrypoint `https`, Zertifikate über den Resolver `letsencrypt`.

### Warum eine öffentliche Domain

Zunder läuft unter **`zunder.rubeen.dev`** (öffentlich) und nicht unter `*.rubeen.home` (Tailscale). Der Grund ist der MCP-Endpoint `/mcp`: claude.ai ruft Connectors aus der Cloud von Anthropic auf und kommt nicht ins Tailnet. Auch Claude Code auf fremden Rechnern und Agenten in CI-Läufen erreichen so dieselbe Instanz.

Was das für die Sicherheit heißt:

- Ohne Anmeldung erreichbar sind nur `/healthz`, `/.well-known/apple-app-site-association` (Universal Links der iOS-App, siehe [`apps/zunder-app/README.md`](../apps/zunder-app/README.md#zunder-links-öffnen-die-app-ios)), die Login-Strecke unter `/auth/*`, die statischen Dateien der Web-UI und der OAuth-Autorisierungsserver für claude.ai (siehe [claude.ai](#claudeai)):
  - Metadaten unter `/.well-known/oauth-protected-resource`, `/.well-known/oauth-protected-resource/mcp` und `/.well-known/oauth-authorization-server`,
  - die offene dynamische Client-Registrierung `POST /oauth/register` (höchstens 30 Registrierungen pro Stunde und 500 Clients insgesamt; Clients ohne gültige Freigabe verschwinden nach einem Tag),
  - `GET /oauth/authorize` (prüft die Anfrage und leitet ohne Session auf den Login um; die Freigabe `POST /oauth/authorize` verlangt eine Session),
  - `POST /oauth/token` und `POST /oauth/revoke` (wirken nur mit einem Code, Refresh- oder Access-Token aus einer erteilten Freigabe).

  Alles unter `/api/*` verlangt eine Session oder einen API-Token, `/mcp` einen API-Token oder ein OAuth-Access-Token, `/intake/*` den Token eines [Eingangs](#eingänge), `/ask/*` den Warte-Token einer Rückfrage (kein API-Token, gilt nur für diese eine Aufgabe, nur lesend). Wer vor Traefik eine IP-Allowlist oder Forward-Auth schaltet, muss `/.well-known/*` und `/oauth/*` (wie `/mcp`) davon ausnehmen, sonst funktioniert der claude.ai-Connector nicht; ebenso `/intake/*`, wenn ein Einwerfer von außen kommt (oder dessen Adresse in die Allowlist aufnehmen), und `/ask/*`, denn Agenten in Cloud-Umgebungen warten von außen auf Antworten (dort muss `zunder.rubeen.dev` in den erlaubten Hosts stehen). Der Endpunkt hält Anfragen bis zu 300 Sekunden offen; Proxy-Timeouts dürfen nicht darunter liegen.
- Anmelden darf sich genau eine Person (`ZUNDER_OIDC_ALLOWED_EMAIL` bzw. `ZUNDER_OIDC_ALLOWED_SUBJECT`).
- API-Tokens liegen in der Datenbank nur als SHA-256-Hash und sind einzeln widerrufbar.
- TLS übernimmt Traefik.

## Erstinbetriebnahme

### 1. OIDC-Client in Pocket-ID anlegen

In der Pocket-ID-Administration unter **OIDC Clients → Add OIDC Client**:

| Feld | Wert |
|---|---|
| Name | `Zunder` |
| Callback URLs | `https://zunder.rubeen.dev/auth/callback` |
| Logout Callback URLs | `https://zunder.rubeen.dev/` (optional) |
| Public Client | aus (Zunder ist ein vertraulicher Client mit Secret) |
| PKCE | an (Zunder nutzt Authorization Code + PKCE) |

Danach notieren:

- **Client ID** → `ZUNDER_OIDC_CLIENT_ID`
- **Client Secret** (wird nur einmal angezeigt) → `ZUNDER_OIDC_CLIENT_SECRET`
- **Issuer** = Basis-URL von Pocket-ID, z. B. `https://id.example.com` → `ZUNDER_OIDC_ISSUER`. Zunder liest daraus `/.well-known/openid-configuration`.

Optional kann der Client in Pocket-ID auf eine Benutzergruppe beschränkt werden. Zunder prüft unabhängig davon selbst, wer sich anmeldet.

### 2. Ordner auf dem Server anlegen

```sh
mkdir -p ~/server/zunder/data
cd ~/server/zunder
# compose.yaml, .env.example und generate-secrets.sh aus deploy/ hierher kopieren, z. B.:
for f in compose.yaml .env.example generate-secrets.sh; do
  curl -fsSLO "https://raw.githubusercontent.com/rubenvitt/zunder/main/deploy/$f"
done
chmod +x generate-secrets.sh
sudo chown 10001:10001 data   # der Container läuft als uid/gid 10001
```

### 3. Geheimnisse erzeugen und starten

```sh
cd ~/server/zunder
./generate-secrets.sh
docker compose pull
docker compose up -d
docker compose logs -f zunder
```

Das Skript

- erzeugt `ZUNDER_SESSION_SECRET` (64 Zeichen, zufällig),
- fragt Issuer, Client ID, Client Secret und die erlaubte E-Mail ab,
- fragt optional Timing-Token und Timing-Projekt ab (leer lassen = Timing-Brücke aus; beides lässt sich auch später in der Web-UI unter **Einstellungen** eintragen),
- schreibt das Ergebnis nach `.env` neben `compose.yaml` (Rechte 600). `compose.yaml` lädt sie per `env_file`.

`.env.example` bleibt unverändert: Es ist die Vorlage mit den Platzhaltern `WILL_BE_GENERATED`, `CHANGEME_MANUAL` und `CHANGEME_OPTIONAL`. Im Repo ist `deploy/.env` von Git ignoriert.

Voraussetzungen auf dem Server: das externe Netzwerk `proxy` mit Traefik (Entrypoint `https`, Zertifikats-Resolver `letsencrypt`) und ein DNS-Eintrag für `zunder.rubeen.dev`. Heißen Netzwerk, Entrypoint oder Resolver dort anders, die drei Werte in `compose.yaml` anpassen (`docker network ls`, Traefik-Konfiguration unter `~/server/traefik/`).

Ist das GHCR-Paket privat, braucht der Server eine Anmeldung: `docker login ghcr.io` mit GitHub-Nutzer und Personal Access Token (`read:packages`). Alternativ das Paket in den GitHub-Einstellungen auf öffentlich stellen; es enthält keine Geheimnisse.

### Automatisches Ausrollen (optional)

Nach jedem grünen Push auf `main` legt die CI ein GitHub-Deployment (Umgebung `production`, `payload.tag` = voller Commit-SHA) an, wie bei den anderen Projekten auf r-server. Der `~/server/deploy-agent` holt es ab, zieht `ghcr.io/rubenvitt/zunder:<sha>`, startet neu, wartet auf `healthy` und meldet Erfolg oder Fehler zurück. Damit das greift, muss Zunder im deploy-agent eingetragen sein. Ohne Eintrag bleibt das Deployment auf GitHub einfach in der Warteschlange und es passiert nichts.

### 4. Prüfen

```sh
curl -fsS https://zunder.rubeen.dev/healthz
# {"status":"ok","version":"0.1.0"}
```

Dann `https://zunder.rubeen.dev` im Browser öffnen, über Pocket-ID anmelden und unter **Tokens** den ersten API-Token anlegen.

## Umgebungsvariablen

| Variable | Wert im Stack | Herkunft |
|---|---|---|
| `ZUNDER_PUBLIC_URL` | `https://zunder.rubeen.dev` | statisch in `compose.yaml` |
| `ZUNDER_BIND` | `0.0.0.0:8080` | statisch (auch Image-Default) |
| `ZUNDER_DATA_DIR` | `/data` | statisch (auch Image-Default) |
| `ZUNDER_WEB_DIR` | `/app/web` | statisch (auch Image-Default) |
| `ZUNDER_BACKUP_HOUR` | `3` | statisch; Stunde in der Zeitzone `TZ` |
| `TZ` | `Europe/Berlin` | statisch (auch Image-Default, `tzdata` ist im Image); bestimmt, was „3 Uhr“ heißt |
| `ZUNDER_OIDC_ISSUER` | Pocket-ID-URL | `.env`, manuell |
| `ZUNDER_OIDC_CLIENT_ID` | aus Pocket-ID | `.env`, manuell |
| `ZUNDER_OIDC_CLIENT_SECRET` | aus Pocket-ID | `.env`, manuell |
| `ZUNDER_OIDC_ALLOWED_EMAIL` | E-Mail des eigenen Pocket-ID-Kontos | `.env`, manuell |
| `ZUNDER_OIDC_ALLOWED_SUBJECT` | Alternative zur E-Mail: `sub` des Kontos (in Pocket-ID die Benutzer-ID) | nicht gesetzt; bei Bedarf in `compose.yaml` ergänzen |
| `ZUNDER_SESSION_SECRET` | zufällig | `.env`, generiert |
| `ZUNDER_TIMING_TOKEN` | Timing-API-Token | `.env`, optional (leer = aus); ein Token aus den **Einstellungen** der Web-UI hat Vorrang |
| `ZUNDER_TIMING_PROJECT` | Timing-Projekt für Flammen: Self-Link (z. B. `/projects/1`) oder Projekttitel, wird unverändert an Timing gegeben (eine reine Zahl liest Timing als Titel) | `.env`, optional; ein Projekt aus den **Einstellungen** hat Vorrang |
| `ZUNDER_WORKTIME_URL` | Adresse von r-worktime; gesetzt, startet und stoppt die Flammen-Brücke den Timer dort statt in Timing. Token (API-Token aus r-worktime, **Einstellungen → Erfassung & API**) und Projekt (Pfad wie `Arbeit ▸ Kunde`) stehen in denselben Feldern wie bei Timing. Ziele nennen ihre Projekte dann als Pfad (`timing_projects`); Ziele mit Timing-Self-Links zählen nach dem Wechsel nichts mehr. Nur mit r-worktime zeigt das Logbuch „Erledigt“ die private Zeit je Tag (`GET /api/day-hours`, ZUN-67) | `.env`, optional (leer = Timing) |
| `ZUNDER_GITHUB_TOKEN` | GitHub-Token, mit dem der Server den Status verlinkter PRs liest: Fine-grained Token mit Lesezugriff auf *Pull requests* und *Commit statuses* der betroffenen Repos, oder ein klassischer Token mit `repo` (liest auch die Checks der CI) | `.env`, optional (leer = PR-Links ohne Status); ein Token aus den **Einstellungen** der Web-UI hat Vorrang |
| `ZUNDER_BOOTSTRAP_TOKEN` | fester API-Token `zt_…` | nicht gesetzt; nur für Tests oder eine Inbetriebnahme ohne Web-Login |
| `ZUNDER_DEV_AUTH` | `true` = Login ohne OIDC | **nie in Produktion**, nur lokal |
| `ZUNDER_DEV_AUTH_ALLOW_REMOTE` | `true` = Dev-Auth auch mit nicht lokaler `ZUNDER_BIND` (nur für einen lokalen Container mit `-p 127.0.0.1:…`) | **nie in Produktion** |
| `OTEL_EXPORTER_OTLP_ENDPOINT` | `http://otel-gateway:4318` | Stack auf r-server; gesetzt = Traces per OTLP/HTTP (protobuf) an `<Endpunkt>/v1/traces` senden, leer = nichts senden ([Tracing und Logs](#tracing-und-logs)) |
| `OTEL_SERVICE_NAME` | `zunder` | optional, Default `zunder` |
| `ZUNDER_LOG_FORMAT` | `json` oder `text` | optional; Default `json`, wenn Traces gesendet werden, sonst `text` |
| `RUST_LOG` | Log-Filter | optional, Default `info` |

Den Timing-Token nutzt der Server auch für die **Timing-Zeit pro Ziel** (Ziele-Ansicht und MCP `goal_input`): Er fragt dafür Timings Bericht (`GET /report`, nur Zeiteinträge, keine Titel oder Notizen) für die Projekte, die Claude einem Ziel zuordnet. Ohne Token zeigt die Ansicht einfach keine Timing-Zeit.

Leere Werte gelten als nicht gesetzt. Timing und der GitHub-Token lassen sich statt über `.env` auch in der Web-UI unter **Einstellungen** einrichten: Die Werte liegen dann in der Datenbank (Tabelle `settings`, Tokens im Klartext, also auch in den Backups), gelten sofort ohne Neustart und überschreiben die Variablen; „Zurücksetzen“ dort lässt wieder die Variablen gelten. Der Abschnitt GitHub verlinkt die GitHub-Seite für einen neuen Fine-grained Token, auf der Name, Ablauf (366 Tage) und die Leserechte *Pull requests* und *Commit statuses* schon ausgewählt sind; Besitzer und Repos wählt man dort selbst. Fine-grained Tokens können die Checks-API nicht lesen; bleibt der CI-Status leer, hilft ein klassischer Token mit `repo` (ebenfalls verlinkt). Wer das Session-Secret ändert, meldet alle Browser-Sessions ab; API-Tokens bleiben gültig.

## Tracing und Logs

Mit `OTEL_EXPORTER_OTLP_ENDPOINT` schickt der Server Traces per OTLP/HTTP (protobuf) an `<Endpunkt>/v1/traces` (auf r-server der `otel-gateway` im Netz `telemetry`, weiter nach Tempo). Ohne die Variable startet kein Exporter und es verlässt nichts den Prozess. Weitere Standardvariablen des OTLP-Exporters (`OTEL_EXPORTER_OTLP_HEADERS`, `…_TIMEOUT`) gelten. Gesampelt wird alles (`ParentBased(AlwaysOn)`), gesendet wird gebündelt; beim Herunterfahren wartet der Server höchstens 2 s auf den Rest.

Was ein Trace enthält:

- **Eingehende Anfrage:** ein Span je Anfrage, benannt nach Methode und Routen-Vorlage (`GET /api/tasks/{id}`), mit Statuscode. Ein `traceparent` (W3C) von Traefik wird fortgesetzt. Kein roher Pfad, keine Query, keine Bodies, keine Header. Der Span endet, sobald die Antwort-Kopfzeilen stehen; SSE-Streams (`/api/sync/events`, `/mcp`) halten ihn nicht offen. 5xx markieren den Span als Fehler.
- **Datenbank:** ein Span `sqlite` je Datenbankauftrag mit der Stelle im Code (`code.file.path`, `code.line.number`), kein SQL und keine Werte.
- **Ausgehende Anfragen** (OIDC, Timing, r-worktime, GitHub, Jev): ein Span je Anfrage mit Methode, Host und Statuscode; `traceparent` geht mit.
- **Hintergrundläufe:** eigene Root-Spans für das nächtliche Backup (`backup.nightly`), die Übertragungen an r-worktime (`worktime.push_*`) und das Nachtragen des Flammen-Logs beim Start (`flame_log.backfill`).
- **Fehler:** interne Fehler als Span-Event `exception` (`exception.message`) und Span-Status `error`.

Logs gehen nach stdout, als JSON-Zeilen (`ZUNDER_LOG_FORMAT=json`, Default bei aktivem Export) oder als Text. Eine JSON-Zeile innerhalb eines Spans trägt `"trace_id"` und `"span_id"`, darüber verlinkt Grafana von Loki nach Tempo. JSON ist an den Export gekoppelt, damit lokale Läufe, Tests und fremde Installationen das lesbare Textformat behalten.

## API-Tokens

- Anlegen und widerrufen in der Web-UI unter **Tokens** (nur mit Browser-Session, nicht per Token).
- Ein Token hat die Form `zt_<43 Zeichen>` und wird **nur einmal** angezeigt. Gespeichert wird nur der SHA-256-Hash.
- Je Verwendung ein eigener Token mit sprechendem Namen, z. B. `claude-code-laptop`, `import`, `funke-iphone` (claude.ai braucht keinen Token, siehe [claude.ai](#claudeai)). Der Name erscheint im Änderungsprotokoll als Quelle (`mcp:<name>`), und ein verlorenes Gerät lässt sich einzeln sperren.
- Die Token-Liste zeigt `last_used_at`. Tokens, die lange nicht benutzt wurden, widerrufen.
- Verwendung: Header `Authorization: Bearer zt_…`, sowohl für `/api/*` als auch für `/mcp`.
- Darunter stehen unter **Verbundene Apps** die per OAuth verbundenen Clients (z. B. claude.ai) mit Ziel-Host und letzter Nutzung. **Trennen** widerruft die Verbindung sofort samt allen Tokens.

## Eingänge

Ein Eingang lässt einen fremden Server Aufgaben in **genau ein Projekt** einwerfen, ohne dass dort ein API-Token liegt. Gedacht ist das für die iuk-suite: Viele DRK-Mitglieder nutzen sie, ein `zt_…`-Token dort hätte Lese- und Schreibzugriff auf alle Lebensbereiche. Ein Eingangs-Token (`zi_…`) kann dagegen nur anlegen: nichts lesen, nichts ändern, nichts verschieben, keine anderen Projekte. `/api/*` und `/mcp` nehmen ihn nicht an, umgekehrt nimmt der Eingang keinen API-Token an. Details im [Vertrag, 3.3](superpowers/plans/2026-10-11-zunder-implementation.md#33-eingänge).

Anlegen:

1. Zielprojekt anlegen, für Rückmeldungen am besten ein Dev-Projekt mit Schlüssel (dann sind `bug` und `feature` erlaubt und jede Aufgabe bekommt eine Kennung), z. B. „IDA Eingang“ mit Repo `rubenvitt/iuk-suite`, Schlüssel `IDAE`, Ansicht Board.
2. In der Web-UI unter **Tokens → Eingänge** einen Namen (erscheint im Änderungsprotokoll als Quelle `intake:<name>`) und das Zielprojekt wählen, **Eingang anlegen**. Der Token wird **nur einmal** angezeigt; gespeichert wird nur sein SHA-256-Hash. Abgeschlossene Projekte stehen nicht zur Wahl.
3. Den Token beim Einwerfer hinterlegen, für die iuk-suite in deren `.env`:

   ```sh
   SUITE_RUECKMELDUNG_ZUNDER_URL=https://zunder.rubeen.dev
   SUITE_RUECKMELDUNG_ZUNDER_TOKEN=zi_…
   ```

Einwerfen (das macht der fremde Server):

```sh
curl -sS https://zunder.rubeen.dev/intake/v1/tasks \
  -H "Authorization: Bearer zi_…" -H "Content-Type: application/json" \
  -d '{"external_id":"rm-17","title":"Karte lädt nicht","type":"bug"}'
# 201 {"id":"…","ref":"IDAE-1"}; dieselbe external_id noch einmal: 200 mit derselben Aufgabe
```

Gut zu wissen:

- Die Aufgabe landet immer offen im Projekt des Eingangs, die Anfrage kann kein anderes Ziel nennen. Ist das Projekt gelöscht oder abgeschlossen, antwortet der Eingang mit `409`.
- Je Eingang höchstens 30 neue Aufgaben pro Stunde (gleitend), danach `429` mit `Retry-After`.
- Die Liste zeigt die letzte Nutzung. **Widerrufen** sperrt den Token sofort (`401`); für einen neuen Token einen neuen Eingang anlegen.
- Traefik reicht `/intake/*` mit der Regel `Host(...)` schon an den Container durch, es braucht keine eigene Regel. Steht vor Zunder eine IP-Allowlist, darf sie `/intake/*` nicht aussperren, wenn der Einwerfer von außen kommt.
- Server-Logs enthalten weder Tokens noch Inhalte der Anfragen.

## Kalender-Feed

Geplante Flammen (Aufgaben mit Phönix-Rolle „Flamme“ und einer Fälligkeit mit Uhrzeit) stehen als Termine von zwei Stunden in einem abonnierbaren Kalender. Details im [Vertrag, 4.4](superpowers/plans/2026-10-11-zunder-implementation.md#44-kalender-feed).

1. In der Web-UI unter **Einstellungen → Kalender** auf **Feed einrichten** klicken.
2. Eine der beiden Adressen kopieren (sie wird **nur einmal** angezeigt):
   - **Nur Flammen**: `https://zunder.rubeen.dev/calendar/zc_….ics`
   - **Flammen und alle Aufgaben mit Uhrzeit**: dieselbe Adresse mit `?scope=all`; andere Aufgaben erscheinen mit 30 Minuten und als frei markiert.
3. Im Kalender abonnieren, z. B. macOS-Kalender: **Ablage → Neues Kalenderabonnement**, Ort **iCloud** wählen, damit das Abo auf iPhone und in Fantastical ankommt; Aktualisierung alle 15 Minuten (oder häufiger, wenn die App es erlaubt).

Gut zu wissen:

- Die Adresse ist der Schlüssel: Wer sie kennt, sieht, was im Feed steht (Titel, Kennung, Ort und Zeit der Termine), aber nichts darüber hinaus, und ändern kann er nichts. Der Server speichert nur den SHA-256-Hash. Abo-Dienste (z. B. iCloud) und Proxy-Logs sehen die Adresse; sie gehört deshalb nicht in Notizen oder Chats.
- **Neue Adresse erzeugen** macht die alte sofort ungültig (Abos neu einrichten), **Abschalten** beendet den Feed.
- Ein Termin hängt fest an seiner Aufgabe: Verschieben ändert ihn, Erledigen setzt ein ✓ davor, Verwerfen oder Löschen entfernt ihn. Fälligkeiten nur mit Datum (ohne Uhrzeit) erscheinen nicht.
- Für Skripte gibt es denselben Feed unter `/api/calendar.ics` mit einem API-Token.

## Vorschläge mit Jev

Optional schlägt das Entscheidungsmodell Jev (TypeSafe AI) für offene Aufgaben Gewicht, „für wen“ und, in der Inbox, den Ort vor. Details im [Vertrag, 4.5](superpowers/plans/2026-10-11-zunder-implementation.md#45-vorschläge-zum-einordnen-jev).

1. In der Web-UI unter **Einstellungen → Jev** den API-Key von TypeSafe eintragen; Version leer lassen (fest `jev-1.14.0`) oder eine andere feste Version nennen.
2. Bereiche, die nie hinausgehen sollen, als **privat** anhaken.
3. Fertig: Öffnest du eine Aufgabe, bei der Gewicht oder „für wen“ fehlt (oder die in der Inbox liegt), fragt Zunder Jev von selbst, im Browser wie in der App, und zeigt die Vorschläge oben als Chips; ein Tipp übernimmt. Was Jev zu mindestens 90 % sicher weiß, steht gleich im leeren Feld (mit **Rückgängig**). Dabei gehen Titel, Beschreibung und, bei Inbox-Aufgaben, die Namen der aktiven, nicht privaten Projekte und Bereiche an Jev; Aufgaben aus privaten Bereichen und Dev-Projekten nie.

4. Optional vorab **Probelauf** (unter den Einstellungen): Jev beantwortet bis zu 100 Aufgaben, die du schon eingeordnet hast, und die Tabelle zeigt je Frage, wie oft es richtig lag, auch nur für Vorschläge ab einer Wahrscheinlichkeit (p ≥ 0,5 … 0,9). Gespeichert wird dabei nichts, Tokens kostet es trotzdem. Die Übernahmequote im Alltag zeigt dieselbe Aufteilung nach Schwellen.

Es gibt keine Umgebungsvariable dafür; der Key liegt in der Tabelle `settings` (Klartext, also auch in den Backups). Jede Anfrage kostet bei TypeSafe Tokens; die Einstellungen zeigen die Summe und wie oft du Vorschlägen gefolgt bist.

## MCP verbinden

Endpoint: `https://zunder.rubeen.dev/mcp` (Streamable HTTP, JSON-RPC 2.0, Protokollversion `2025-06-18`). Werkzeuge: siehe Vertrag, Abschnitt 4, und [`umstieg.md`](umstieg.md) für die Zuordnung zu den ClickUp-Werkzeugen.

### Claude Code

Für alle Projekte auf diesem Rechner:

```sh
claude mcp add --transport http --scope user zunder https://zunder.rubeen.dev/mcp \
  --header "Authorization: Bearer zt_…"
```

Oder projektbezogen in `.mcp.json`, mit dem Token aus einer Umgebungsvariable statt im Klartext:

```json
{
  "mcpServers": {
    "zunder": {
      "type": "http",
      "url": "https://zunder.rubeen.dev/mcp",
      "headers": { "Authorization": "Bearer ${ZUNDER_TOKEN}" }
    }
  }
}
```

Prüfen mit `claude mcp list` bzw. `/mcp` in einer Sitzung.

### claude.ai

claude.ai verbindet sich per OAuth (MCP-Authorization); Zunder bringt dafür einen eigenen kleinen Authorization-Server mit, die Anmeldung läuft über den normalen Pocket-ID-Login. Einen Token muss man dafür nicht anlegen.

1. In claude.ai **Einstellungen → Connectors → Benutzerdefinierten Connector hinzufügen**.
2. Name `Zunder`, URL **`https://zunder.rubeen.dev/mcp`**. Die erweiterten Einstellungen (OAuth-Client-ID und -Secret) leer lassen: claude.ai registriert sich selbst.
3. **Verbinden** öffnet Zunder im Browser. Ohne aktive Sitzung kommt zuerst der Pocket-ID-Login, danach die Freigabeseite „Zugriff erlauben?“ mit dem Namen des Clients (`Claude`) und dem Ziel `claude.ai`. Steht dort ein anderes Ziel, **Ablehnen**.
4. Nach **Erlauben** ist der Connector verbunden. Änderungen erscheinen im Änderungsprotokoll als „Agent · Claude (OAuth)“ (Quelle `mcp:oauth:Claude`).

Gut zu wissen:

- claude.ai erneuert den Zugriff selbst (Access-Token 1 Stunde, Refresh-Token 30 Tage, bei jeder Erneuerung neu). Wer den Connector 30 Tage nicht nutzt, verbindet ihn neu.
- Trennen: in Zunder unter **Tokens → Verbundene Apps → Trennen** oder in claude.ai den Connector entfernen. Bei einer erneuten Verbindung registriert sich claude.ai neu und Zunder fragt wieder nach der Freigabe.
- Voraussetzungen: `ZUNDER_PUBLIC_URL` ist genau `https://zunder.rubeen.dev` (daraus entstehen Issuer, Ressource und alle Endpunkte), und Traefik leitet auch `/.well-known/*` und `/oauth/*` an den Container (die Regel `Host(...)` tut das). Ändert sich die öffentliche URL, werden alle OAuth-Tokens ungültig und der Connector muss neu verbunden werden.
- Prüfen ohne claude.ai: `curl -s https://zunder.rubeen.dev/.well-known/oauth-protected-resource` muss `"resource":"https://zunder.rubeen.dev/mcp"` liefern, und `curl -si -X POST https://zunder.rubeen.dev/mcp` einen `401` mit `WWW-Authenticate: Bearer resource_metadata=…`.
- Zeigt claude.ai „Authorization with the MCP server failed“, im Log von Zunder nach `OAuth` suchen (Registrierung, Freigabe, Wiederverwendung eines Refresh-Tokens werden geloggt, Tokens nie).

Claude Code und eigene Agenten nutzen weiter API-Tokens per Header (siehe oben); das bleibt unverändert.

### Andere Agenten und Handtest

```sh
curl -sS https://zunder.rubeen.dev/mcp \
  -H "Authorization: Bearer $ZUNDER_TOKEN" \
  -H "Content-Type: application/json" \
  -H "Accept: application/json, text/event-stream" \
  -d '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"handtest","version":"0"}}}'
```

Ohne gültigen Token antwortet der Endpoint mit `401`.

## Health-Endpoint

- `GET /healthz` ohne Anmeldung → `{"status":"ok","version":"…"}` mit HTTP 200, sobald die Datenbank offen ist.
- Das Image hat einen Docker-`HEALTHCHECK` (`zunder-server healthcheck` fragt `/healthz` auf dem Port aus `ZUNDER_BIND` ab, alle 30 s, in den ersten 20 s nach dem Start alle 2 s). Traefik leitet erst auf einen Container mit Status `healthy` weiter; nach einem Neustart oder Stack-Update ist Zunder dadurch nach etwa 2 s wieder erreichbar. Status abfragen:

  ```sh
  docker inspect --format '{{.State.Health.Status}}' zunder
  ```

- Für ein externes Monitoring (z. B. Uptime Kuma) `https://zunder.rubeen.dev/healthz` prüfen und auf das Schlüsselwort `"ok"` achten.
- Der Healthcheck liest `ZUNDER_BIND` und folgt damit einem geänderten Port; ein eigener Healthcheck in der Compose-Datei ist nicht nötig.

## Backups

### Automatisch

- Jede Nacht zur Stunde `ZUNDER_BACKUP_HOUR` (Default 3, Zeitzone `TZ`) schreibt der Server per `VACUUM INTO` eine konsistente Kopie der Datenbank nach `/data/backups/`.
- Die **14** neuesten Backups bleiben liegen, ältere löscht der Server.
- `VACUUM INTO` läuft bei laufendem Betrieb und erzeugt eine kompakte, in sich geschlossene Datei ohne WAL.

### Vom Server wegkopieren

Die Backups liegen im selben Ordner wie die Datenbank und schützen damit nur vor Bedienfehlern und kaputten Updates, nicht vor einem Plattenausfall. Auf dem Host ist das `~/server/zunder/data/` (Datenbank) bzw. `~/server/zunder/data/backups/`; beides liegt unter `~/server` und damit in der normalen Server-Sicherung.

### Manuelles Backup (z. B. vor einem Update)

```sh
docker exec zunder sqlite3 /data/zunder.db "VACUUM INTO '/data/manuell-$(date +%F-%H%M).db'"
```

Manuelle Kopien bewusst nicht nach `/data/backups/` legen, damit die Rotation sie nicht wegräumt.

### Wiederherstellen

1. Zunder stoppen: `cd ~/server/zunder && docker compose stop zunder`.
2. Gewünschtes Backup auswählen und an die Stelle der Datenbank kopieren. Die alte Datenbank wird zur Sicherheit beiseitegelegt, WAL- und SHM-Dateien müssen weg:

   ```sh
   docker compose run --rm --no-deps --entrypoint sh zunder
   # im Container:
   ls -l /data/backups/
   mkdir -p /data/vor-wiederherstellung
   mv /data/zunder.db /data/zunder.db-wal /data/zunder.db-shm /data/vor-wiederherstellung/ 2>/dev/null
   cp /data/backups/<DATEI> /data/zunder.db
   sqlite3 /data/zunder.db "PRAGMA integrity_check"   # muss "ok" ausgeben
   exit
   ```

3. `docker compose start zunder` und `/healthz` prüfen.
4. Alle offenen Browser-Tabs neu laden. Änderungen nach dem Zeitpunkt des Backups sind weg, außer ein Client hat sie noch ungesendet in seiner Warteschlange und schickt sie erneut. Die Tauri-App merkt beim nächsten Abgleich selbst, dass das Operations-Log des Servers nicht mehr zu ihrem passt, verwirft ihre bestätigten Daten, behält ihre noch nicht gesendeten Änderungen und lädt den Snapshot neu; dazu muss sie nur einmal mit dem Server abgleichen.
5. Wenn alles passt, `/data/vor-wiederherstellung/` löschen.

## Updates

- Jeder Push auf `main` baut `ghcr.io/rubenvitt/zunder:latest` neu (dazu `sha-<kurz>` und den vollen Commit-SHA als Tag). Jedes Release (automatisch nach einem grünen Push auf `main` mit `feat:`/`fix:`-Commits, siehe [`apps/zunder-app/README.md`](../apps/zunder-app/README.md#updates-und-releases)) hängt zusätzlich die Versions-Tags an, etwa `1.2.3`, `1.2` und `1` (bei `0.x` ohne den Major-Tag).
- Einspielen von Hand: `cd ~/server/zunder && docker compose pull && docker compose up -d` (oder `~/server/server.sh update` für alle Stacks). Mit eingetragenem deploy-agent passiert das nach jedem grünen Push auf `main` automatisch (siehe [Automatisches Ausrollen](#automatisches-ausrollen-optional)).
- Vorher ein manuelles Backup ziehen (siehe oben). Datenbank-Migrationen laufen beim Start des Servers.
- **Zurückrollen:** in `compose.yaml` statt `latest` den vorherigen Tag eintragen (`sha-<commit>` oder Versionsnummer) und `docker compose up -d`. Hat die neue Version das Schema migriert, zusätzlich das Backup von vor dem Update wiederherstellen.
- Wer Updates bewusst steuern will, pinnt in `compose.yaml` eine Version statt `latest`.

### Umstellung der IDs auf CUID2 (einmalig)

Die erste Version mit Schema 5 stellt beim Start alle IDs von UUID auf CUID2 um, ohne Zutun:

1. Sie schreibt `backups/vor-cuid2-<UTC-Zeit>.db` (wird nie automatisch gelöscht).
2. Sie rechnet Oplog und Bezüge in einer Transaktion um und baut den Zustand neu auf. Im Log steht `IDs switched to CUID2` mit der Zahl der Operationen.
3. Die Zuordnung alt → neu liegt in `<Datenverzeichnis>/id-zuordnung-<UTC-Zeit>.json` (`entity`, `old_id`, `new_id`, `name`).

Vorher bzw. danach:

- **Apps zuerst aktualisieren.** Web-UI und App (ab dieser Version) rechnen ihre gespeicherten Daten und noch nicht abgeglichene Änderungen beim Start selbst um. Eine ältere App-Version kann mit dem umgestellten Server nicht mehr abgleichen.
- **Alte IDs funktionieren weiter** als Eingabe: im MCP (`task_id`, `area_id`, `project_id`), in Links `#/aufgabe/<uuid>`, beim Import (`existing_id`) und in Pushes von Clients, die noch UUIDs erzeugen (Funke). Die Umrechnung ist fest, deshalb muss nichts sofort angepasst werden.
- **Vault:** Die `zunder_id`s in den Notizen sind noch die alten. Mit der Zuordnungsliste lassen sie sich ersetzen; bis dahin findet das MCP die Bereiche und Projekte auch über die alte ID.
- **Zurückrollen:** Eine ältere Version startet nicht mit Schema 5. Dann `vor-cuid2-….db` wie unter [Wiederherstellen](#wiederherstellen) einspielen; alles, was seit der Umstellung geändert wurde, ist danach weg.

### Kommentare (Schema 6)

Die erste Version mit Schema 6 baut beim Start die Tabellen `ops` und `entities` neu auf, damit sie Kommentare aufnehmen (eine Transaktion; Cursor und Daten bleiben). Vorher ein manuelles Backup ziehen. Die Zunder-App muss danach mindestens diese Version haben, sonst scheitert ihr Abgleich, sobald es den ersten Kommentar gibt. **Zurückrollen:** Eine ältere Version startet nicht mit Schema 6; dann das Backup von vor dem Update einspielen.

### Eingänge (Schema 7)

Schema 7 legt nur die neuen Tabellen `intake_channels` und `intake_submissions` an; bestehende Daten bleiben unberührt. **Zurückrollen:** Eine ältere Version startet nicht mit Schema 7; dann das Backup von vor dem Update einspielen.

### Idempotenzschlüssel (Schema 9)

Schema 9 legt nur die neue Tabelle `task_client_refs` an (Schlüssel `client_ref` von MCP `create_task`); bestehende Daten bleiben unberührt. **Zurückrollen:** Eine ältere Version startet nicht mit Schema 9; dann das Backup von vor dem Update einspielen.

### Timing-Stunden pro Ziel (ZUN-66)

Ziele bekommen das Feld `timing_projects` (Timing-Projekte, deren Zeiteinträge auf das Ziel einzahlen). Eine Migration gibt es nicht. **App-Update nötig:** Eine ältere Desktop- oder iOS-App kennt das Feld nicht; sobald Claude die erste Zuordnung schreibt, scheitert ihr Abgleich mit einem Sync-Protokollfehler, bis sie aktualisiert ist (keine Daten gehen verloren). Deshalb **erst die iOS-App neu bauen**, dann zuordnen. Eine ältere App an einem neuen Server zeigt nur keine Timing-Zeit.

### Fokus der Woche aus Laterne (VCP-166)

Laterne schiebt den Fokus der laufenden Woche (Abschnitt „Feuer-Ziel“ der Feuer-Notiz) mit dem MCP-Werkzeug `set_week_focus` an Zunder, über denselben Zugang wie seine übrigen Zunder-Aufrufe (Laterne-Einstellungen → Zunder); auf Zunder-Seite ist nichts einzurichten. Gespeichert wird er in der Tabelle `settings` (Schlüssel `week_focus`), eine Migration gibt es nicht. Heute in Web-UI und App zeigt ihn über `GET /api/week-focus`. Eine ältere App zeigt einfach keine Zeile; eine Laterne vor dem Update dieses Servers bekommt „Unbekanntes Werkzeug“ und versucht es später wieder.

### Ziele, Tagesplan und Logbuch (Schema 10)

Die erste Version mit Schema 10 (`0010_goals.sql`) baut beim Start die Tabellen `ops` und `entities` neu auf, damit sie die Entität `goal` (Ziele) aufnehmen (eine Transaktion; Cursor und Daten bleiben), und füllt einmalig die Flammen-Historie `flame_log` aus dem Änderungsprotokoll nach (Log: `flame_log backfilled from the op log`, Marker in den Einstellungen: `backfill.flame_log`; jeder weitere Start tut nichts). Vorher ein manuelles Backup ziehen. Neue Aufgabenfelder sind `goal_id`, `planned_on`, `day_rank` und `flame_log` (Vertrag, Abschnitt 2.4). **App-Update nötig:** Eine ältere Desktop- oder iOS-App kennt weder `goal` noch diese Felder; sobald das erste Ziel existiert (Claude legt es per MCP an), scheitert ihr Abgleich mit einem Sync-Protokollfehler, bis die App aktualisiert ist. Es gehen keine Daten verloren: Der Server behält alles, und die App holt es nach dem Update nach. Die Desktop-App aktualisiert sich selbst (siehe [`apps/zunder-app/README.md`](../apps/zunder-app/README.md#updates-und-releases)), iOS braucht einen neuen Build. Die Web-UI kommt mit dem Server. **Zurückrollen:** Eine ältere Version startet nicht mit Schema 10; dann das Backup von vor dem Update einspielen.

### Eingefügte Bilder (Schema 11)

Die erste Version mit Schema 11 (`0011_files.sql`) legt beim Start die Tabelle `files` an (nichts wird umgebaut). Darin liegen Screenshots, die per Strg/Cmd+V oder Ziehen in Beschreibungen, Pläne, Kommentare und die Schnellerfassung eingefügt werden (`/api/files`, Vertrag Abschnitt 3), je Bild höchstens 20 MiB. Sie liegen in der Datenbank und sind damit im nächtlichen Backup; die Datenbank wächst entsprechend. Bilder, deren Text gelöscht wurde, bleiben liegen (noch keine Aufräumfunktion). Im Browser geht das Einfügen sofort; die Desktop- und iOS-App können es ab ihrer nächsten Version (sie bringen ihre Web-UI mit). Eine ältere App fügt keine Bilder ein und zeigt an Stelle eines Bildes nur das Wort „Screenshot“; wer dort eine solche Beschreibung oder einen solchen Kommentar **bearbeitet**, speichert dieses Wort statt des Bildverweises. Bis zum App-Update Texte mit Bildern also im Browser bearbeiten. **Zurückrollen:** Eine ältere Version startet nicht mit Schema 11; dann das Backup von vor dem Update einspielen.

### Warte-Token für Rückfragen (Schema 12)

Die erste Version mit Schema 12 (`0012_answer_tokens.sql`) legt beim Start die Tabelle `answer_tokens` an (nichts wird umgebaut). Darin liegen, nur als Hash, die Warte-Token (`za_…`), die der Server ausstellt, wenn ein Agent eine Aufgabe auf `feedback` setzt; sie erlauben nur `GET /ask/v1/answer` für genau diese Aufgabe und laufen 3 Stunden nach der letzten Nutzung ab (höchstens 7 Tage). Ungültig wird ein Token außerdem, sobald die Antwort ausgeliefert ist, die Aufgabe gelöscht wird oder dieselbe Aufgabe einen neuen Token bekommt (eine noch wartende Anfrage mit dem alten Token endet dann sofort); danach antwortet der Endpunkt mit `410` und dem Hinweis, die Antwort mit `get_task` zu lesen und mit `update_task` (`status: feedback`) einen neuen Token zu holen. Abgelaufene und entwertete Token räumt die periodische Wartung (zusammen mit dem Backup) nach einem Tag Karenz aus der Tabelle. Neue Aufgabenfelder sind `session_url` und `ask_summary`. **App-Update nötig:** Eine ältere Desktop- oder iOS-App kennt diese Felder nicht; sobald ein Agent sie setzt, scheitert ihr Abgleich mit einem Sync-Protokollfehler, bis die App aktualisiert ist. Es gehen keine Daten verloren. **Zurückrollen:** Eine ältere Version startet nicht mit Schema 12; dann das Backup von vor dem Update einspielen.

### Herkunft einer Aufgabe (ZUN-71)

Ohne Schema-Änderung: Aufgaben bekommen das Feld `source` (welcher Client sie angelegt hat, etwa `Zunder`, `Claude` oder der Name eines Eingangs). Der Server schreibt es nach jedem Push für neue Aufgaben und füllt es beim **ersten Start** für alle bestehenden Aufgaben aus dem Änderungsprotokoll nach (ein eigener Push des Servers mit einem Op je Aufgabe; jeder weitere Start findet nichts mehr). Vorher ein manuelles Backup ziehen. **App-Update zuerst:** Eine ältere Desktop- oder iOS-App kennt das Feld nicht und scheitert nach dem Nachfüllen mit einem Sync-Protokollfehler, bis sie aktualisiert ist (keine Daten gehen verloren). Deshalb erst die iOS-App neu bauen, dann den Server ausrollen; die Desktop-App aktualisiert sich selbst. **Zurückrollen:** Eine ältere Server-Version kennt `source` nicht; dann das Backup von vor dem Update einspielen.

### Rhythmen (wiederkehrende Aufgaben)

Ohne Schema-Änderung: Die Felder `recurrence` und `recurrence_prev` sind gewöhnliche Felder im Oplog, Folgeinstanzen legt der Server beim Abschließen an (Zeitzone aus `TZ`, im Container `Europe/Berlin`). Eine **Release-Reihenfolge ist nicht nötig**: Ältere App-Versionen gleichen weiter ab und übernehmen Rhythmus und Folgeinstanzen unverändert, zeigen den Rhythmus aber nicht. Entfernt jemand dort die Fälligkeit einer wiederkehrenden Aufgabe oder hängt sie unter eine andere, lehnt erst der Server das ab, und die App nimmt die Änderung zurück (Meldung in der Sync-Anzeige). **Zurückrollen:** Eine ältere Server-Version liest die Daten, lehnt aber Pushs mit `recurrence` ab (`unknown_field`) und legt keine Folgeinstanzen mehr an.

## Fehlersuche

| Symptom | Prüfen |
|---|---|
| 404 von Traefik / keine Verbindung | Container im Netzwerk `proxy`? Entrypoint `https` und Resolver `letsencrypt` passen zur Traefik-Konfiguration? `docker logs` von Traefik |
| Container startet neu | `docker logs zunder`: meist fehlende oder falsche OIDC-Variablen |
| Login-Schleife oder Fehler nach Pocket-ID | Callback-URL in Pocket-ID exakt `https://zunder.rubeen.dev/auth/callback`? `ZUNDER_PUBLIC_URL` korrekt? Uhrzeit des Servers korrekt? |
| „Nicht berechtigt“ nach erfolgreichem Pocket-ID-Login | `ZUNDER_OIDC_ALLOWED_EMAIL` stimmt nicht mit der E-Mail im Pocket-ID-Konto überein |
| MCP `401` | Token widerrufen oder falsch kopiert; Header `Authorization: Bearer zt_…` |
| Eingang `401` | Eingang widerrufen oder Token falsch kopiert; ein API-Token (`zt_…`) gilt dort nicht |
| Eingang `409` | Zielprojekt gelöscht oder abgeschlossen; Projekt wieder öffnen oder neuen Eingang anlegen |
| Backup fehlt | Logs um `ZUNDER_BACKUP_HOUR`, Zeitzone `TZ`, freier Platz im Volume |
| `unhealthy` | `docker exec zunder zunder-server healthcheck` (Exit-Code und Meldung), dazu `docker logs zunder` |

## Image selbst bauen

```sh
docker build -t zunder .
# beide Architekturen (braucht buildx; QEMU nur für die kleine Runtime-Stufe)
docker buildx build --platform linux/amd64,linux/arm64 -t zunder .
```

Das `Dockerfile` baut Web-UI und Rust auf der Plattform des Build-Rechners und kompiliert für die Zielarchitektur über Kreuz (Debian-Cross-GCC für das gebündelte SQLite). Das ist deutlich schneller und stabiler als `rustc` unter QEMU. Die Abhängigkeiten werden mit `cargo-chef` in einer eigenen Schicht zwischengespeichert. Details stehen als Kommentar im `Dockerfile`.
