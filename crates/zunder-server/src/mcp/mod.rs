//! MCP endpoint: Streamable HTTP under `/mcp` (implementation contract
//! section 4), hand-rolled JSON-RPC 2.0.
//!
//! - `POST /mcp` takes one JSON-RPC message or a batch (array). Requests get
//!   `200 application/json`; notifications and responses alone get `202`
//!   without body. There is no server-initiated stream: `GET` and `DELETE`
//!   answer `405`.
//! - Stateless: no `Mcp-Session-Id` is issued; a header sent by the client
//!   is ignored.
//! - Auth: bearer token only (API token, bootstrap token or OAuth access
//!   token of [`crate::oauth`]); session cookies and dev auth are not
//!   accepted. A `401` names the protected resource metadata in
//!   `WWW-Authenticate` (MCP authorization). Operations carry
//!   `mcp:<token-name>` (`mcp:oauth:<client_name>` for OAuth clients).
//! - A present `Origin` header must match `ZUNDER_PUBLIC_URL` (protection
//!   against DNS rebinding); a present `MCP-Protocol-Version` header must
//!   name a supported version.
//! - Tool failures are results with `isError: true` and a German message;
//!   protocol failures are JSON-RPC errors.
//! - Resources: only the MCP Apps task card ([`card`]).

pub mod args;
pub mod card;
pub mod schema;
pub mod tools;

use axum::body::Bytes;
use axum::extract::rejection::BytesRejection;
use axum::extract::{DefaultBodyLimit, State};
use axum::http::header::WWW_AUTHENTICATE;
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::{json, Map, Value};
use uuid::Uuid;

use crate::app::{App, Source};
use crate::auth::middleware::bearer_token;
use crate::auth::{Principal, PrincipalKind};
use crate::error::AppError;
use crate::oauth;

/// The protocol version this server speaks.
pub const PROTOCOL_VERSION: &str = "2025-06-18";
/// All accepted protocol versions (newest first).
pub const SUPPORTED_VERSIONS: &[&str] = &["2025-06-18", "2025-03-26"];
/// Body limit of `POST /mcp`.
pub const MCP_BODY_LIMIT: usize = 1024 * 1024;

/// JSON-RPC error codes.
pub mod codes {
    pub const PARSE_ERROR: i64 = -32700;
    pub const INVALID_REQUEST: i64 = -32600;
    pub const METHOD_NOT_FOUND: i64 = -32601;
    pub const INVALID_PARAMS: i64 = -32602;
    /// MCP: `resources/read` with an unknown URI.
    pub const RESOURCE_NOT_FOUND: i64 = -32002;
}

const INSTRUCTIONS: &str = "Zunder ist eine persönliche Aufgabenverwaltung. \
Struktur: Bereiche (areas) enthalten Projekte (projects, Art standard oder dev mit GitHub-Repo). \
Jede Aufgabe liegt an genau einer Stelle (location): inbox (uneingeordnet, soll auf null), \
loose (bewusst ohne Zuordnung), area oder project. Unteraufgaben (parent_id, beliebig tief) liegen \
immer an der Stelle ihrer Wurzelaufgabe. Status (englische Codes): open, in_progress, feedback \
und review (beide nur Dev-Projekte), blocked, done, dropped. Typen: aufgabe; bug und feature nur in Dev-Projekten. \
Ein Epic ist einfach eine Aufgabe mit Unteraufgaben (progress zeigt erledigt/gesamt). \
Eine Aufgabe mit offenen Unteraufgaben schließt update_task (done/dropped) nur mit force: true; \
ohne force kommt die Warnung open_subtasks und nichts wird geändert. \
Löschen gibt es über MCP nicht: Was wegfallen soll, setzt update_task auf dropped; \
endgültig löschen kann nur der Mensch in der App. \
Abhängigkeiten: blocked_by nennt die Aufgaben, die vorher erledigt sein müssen; blocks zeigt die \
Gegenrichtung (abgeleitet). Der Server setzt den Status danach: Eine offene Aufgabe, die einen \
noch nicht erledigten Blocker bekommt, wird blocked; ist der letzte Blocker erledigt, verworfen, \
gelöscht oder entfernt, wird sie wieder open (außer sie wartet noch auf jemanden, waiting_on). Kennungen wie ZUN-42 in Beschreibungen und Kommentaren verlinkt die \
Oberfläche auf die Aufgabe. \
filter_tasks blendet erledigte und verworfene Aufgaben 3 Tage nach der Statusänderung aus \
(include_closed zeigt sie), search findet sie immer. Aufgaben werden über task_id (ID oder \
Kennung wie ZUN-42) oder clickup_id adressiert. Projekte können einen Schlüssel (key, z. B. ZUN) \
haben; ihre Aufgaben bekommen dann vom Server eine feste Kennung (ref, ZUN-1, ZUN-2 …), die beim \
Verschieben bleibt. IDs von Bereichen und Projekten liefert list_structure (die ID ist die zunder_id im Vault). \
Dev-Modus: claim_task reserviert eine Aufgabe mit Ablaufzeit, plan, branch und pr_url halten \
Ergebnisse fest, weitere PRs (etwa in anderen Repos) stehen in pr_urls; Zwischenstände gehören als Kommentar an die Aufgabe (add_comment), nicht in die \
Beschreibung; Teile von Beschreibung oder Plan ändert update_task mit description_patch/plan_patch, statt das ganze Feld neu zu schreiben. Wartet ein Agent auf eine Antwort des Menschen (Frage, Entscheidung, Freigabe eines \
Entwurfs), setzt er feedback (Oberfläche: „Rückfrage“). Strukturierte Rückfrage bevorzugen, sobald \
es greifbare Optionen gibt: update_task (oder create_task) mit status: feedback und questions (1–4 \
Fragen mit je 2–6 Optionen, optional eine empfohlen) und optional context (Begründung, Markdown); der Server \
schreibt den Frage-Kommentar selbst, ask_summary ist dann optional. Entwürfe zur Freigabe immer mit \
approval und dem Entwurf als document.markdown, nie nur ein lokaler Pfad; eigene Entscheidungen \
einzeln als decisions, reine Hinweise als notes. Nur wenn ein Bild die Antwort deutlich leichter \
macht (UI-Varianten, sichtbarer Fehler), optional Screenshots oder klickbare Mockups anhängen: \
upload_attachment, dann attachments an der Frage bzw. attachment an einer Option; sparsam, Zunder \
löscht sie nach der Antwort. Ohne Struktur stellt der Agent die Frage vorher als \
Kommentar, und der Wechsel nach feedback braucht ask_summary (Kurzfassung, eine Zeile, höchstens \
120 Zeichen), sonst lehnt der Server mit ask_summary_missing ab; bei claim_task gibt der Agent \
session_url an, den Link zu seinem Chat; \
die Oberfläche zeigt den letzten Kommentar als Frage. Antwortet der Mensch dort, kommt die Aufgabe \
wieder auf in_progress; strukturierte Antworten stehen am Antwort-Kommentar unter answers. Nach update_task auf feedback answer_wait.command im Hintergrund starten \
(Claude Code: Bash mit run_in_background) und den Zug beenden; endet der Befehl, steht die Antwort \
in seiner Ausgabe. Nach 2 Std. Abbruch einfach neu starten. Meldet er HTTP 410 (Token abgelaufen \
oder Antwort schon ausgeliefert), die Antwort mit get_task lesen; einen neuen Token gibt update_task \
mit status: feedback (ohne questions/approval, sonst entsteht eine zweite Frage). \
blocked bleibt für Warten auf andere Aufgaben, Dienste oder Dritte; review \
heißt: PR wartet auf Review. Auf review setzt ein Agent nur, wenn er wirklich sicher ist: Auftrag \
vollständig umgesetzt, Prüfungen gelaufen und grün, keine offenen Fragen. Das sagt er mit \
review_confidence: high; ohne lehnt der Server mit review_unsure ab und ändert nichts. Bei Zweifeln \
bleibt die Aufgabe in_progress, oder er fragt mit feedback. Phönix: phoenix markiert Feuer-Schritte und Flammen einer ISO-Woche; \
start_flame/stop_flame messen Deep-Work-Blöcke (mit Timing, falls angebunden). \
Zeitangaben: due als JJJJ-MM-TT oder RFC 3339 mit Offset, remind_at als RFC 3339. \
Wiederkehrende Aufgaben: recurrence ist der Rhythmus (every, unit day/week/month/year, \
optional weekdays bei Wochen oder day 1–31/last/last_workday bei Monaten und Jahren, from due = fester \
Kalender ab der Fälligkeit oder done = ab Erledigung; day gilt bei Jahren im Monat dieses Ankers, \
fehlt day, gilt sein Tag: bei from due der Tag der Fälligkeit, bei from done der Tag der Erledigung), z. B. jeden Monatsletzten {\"every\":1,\"unit\":\"month\",\"day\":\"last\",\"from\":\"due\"}, \
am letzten Werktag des Monats (Mo–Fr, ohne Feiertage) {\"every\":1,\"unit\":\"month\",\"day\":\"last_workday\",\"from\":\"due\"}. \
Er braucht due und geht nur an Aufgaben ohne parent_id. Wer eine wiederkehrende Aufgabe auf done \
oder dropped setzt, schließt nur diese Instanz: Der Server legt die nächste mit neuer Fälligkeit an \
(gleiche Stelle, ohne Unteraufgaben und Kommentare, recurrence_prev zeigt auf die Vorgängerin) und \
update_task nennt sie unter next_task; verpasste Termine werden übersprungen. Eine neue Instanz \
also nicht selbst anlegen. recurrence: null beendet die Serie; filter_tasks mit recurring: true \
listet die wiederkehrenden Aufgaben. \
Bewusst ohne Fälligkeit: undated_ack: true markiert eine Aufgabe als „bewusst undatiert“ \
(Zeitpunkt der Entscheidung); filter_tasks mit has_due: false und undated_ack: false liefert die \
noch nicht entschiedenen, undated_ack_weeks lässt alte Markierungen ablaufen. \
Einteilung (optional, vor allem außerhalb von Dev-Projekten): weight ist das Gewicht nach Covey \
(brand = wichtig und dringlich, glut = wichtig, nicht dringlich, rauch = nur fürs System dringlich, \
asche = weder noch), for_whom sagt, wer wartet, wenn es sich verschiebt (mich = niemand, uns = \
Partnerschaft oder Haushalt, andere = Zusage an jemanden; nicht: wem es nützt). Beides \
setzen, wenn es aus dem Kontext klar ist, sonst weglassen; filter_tasks filtert danach. \
„Heute nicht“: defer_task schiebt auf morgen, nächste Woche oder einen Tag und zählt mit \
(deferrals). Der dritte Aufschub ist eine Entscheidung des Nutzers (Fehler decision_due): \
streichen, neu schneiden oder ruhen lassen. \
Wartet auf: waiting_on nennt, wer gerade die Entscheidung hat (ein Name). Setzen macht eine \
offene Aufgabe blocked; waiting_on: null macht sie wieder open, wenn kein Blocker mehr offen ist. \
filter_tasks mit has_waiting_on oder waiting_on (Name) findet sie. Zurückgeben (vor allem bei \
rauch): waiting_on setzen, der Status wird blocked, remind_at auf 3 Werktage später zum \
Nachfragen; dem Nutzer einen Satzbaustein vorschlagen, etwa „Ich kann <Titel> oder <andere \
offene Rauch- oder Brand-Aufgabe> diese Woche machen. Was davon ist dir wichtiger?“ oder ohne \
Alternative „Ich schaffe <Titel> diese Woche nicht. Wie wichtig ist es dir?“. Nicht selbst \
verschicken. \
Wochenrückblick und Feuer-Review: week_balance zählt die erledigten Aufgaben einer ISO-Woche \
nach Gewicht und Für wen (wie der Wochenspiegel in Heute); sachlich spiegeln, nicht bewerten. \
Ziele, Tagesplan und Logbuch: Die Ziele (list_goals, create_goal, update_goal) pflegt Claude, \
den Feuersturm aus dem Vault; Ruben pflegt nichts. Jede neue Aufgabe bekommt einen \
Ziel-Vorschlag, immer über suggest_goal statt update_task mit goal_id (Unteraufgaben zählen für \
das Ziel ihrer Wurzelaufgabe, das effektive Ziel steht als goal an der Aufgabe, der letzte \
Vorschlag als goal_proposal); filter_tasks mit goal_id „none“ findet die Lücken. Den Tag plant \
Claude mit plan_day und entries statt task_ids. Für beides gilt: confidence ehrlich angeben, \
„unclear“ ist erlaubt und erwünscht, reason nennt den Bezug (etwa „Titel nennt Steuer, Ziel \
Finanzen Q1“). Zunder übernimmt nur ab der Schwelle und misst, wie oft Ruben folgt. plan_day \
bestimmt den ganzen Tag: die geordnete Liste ist der Plan, Liegengebliebenes, das nicht \
aufgenommen wird, fällt aus Heute heraus. Eine Glut-Aufgabe für mich bevorzugt nach vorn. \
Ein Ziel nennt seine Timing-Projekte in timing_projects (ohne Unterprojekte, nie das \
Flammen-Projekt); Claude pflegt das und bucht fehlende Zeit in Timing nach, statt zu raten. \
Input und Logbuch liest man mit goal_input (Züge, Flammen- und Timing-Minuten je Ziel und Woche) und \
done_log (erledigt und daran gearbeitet je Tag); sachlich spiegeln, nicht bewerten. \
Fokus der Woche: set_week_focus schreibt nur Laterne (aus der Feuer-Notiz der Woche); Heute \
zeigt ihn an. Nicht von Hand setzen, sondern in Laterne ändern. \
Abgelehnte Änderungen kommen mit deutscher Begründung zurück; nichts wird still verworfen.";

/// The `/mcp` route (without state).
pub fn routes() -> Router<App> {
    Router::new()
        .route("/mcp", post(handle_post))
        .layer(DefaultBodyLimit::max(MCP_BODY_LIMIT))
}

fn rpc_error(id: Value, code: i64, message: impl Into<String>) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message.into()}})
}

fn rpc_result(id: Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn check_origin(app: &App, headers: &HeaderMap) -> Result<(), AppError> {
    let Some(origin) = headers.get(axum::http::header::ORIGIN) else {
        return Ok(());
    };
    let allowed = app.config().public_origin();
    if origin.to_str().ok() == Some(allowed.as_str()) {
        Ok(())
    } else {
        Err(AppError::Forbidden(
            "Origin ist für /mcp nicht erlaubt".into(),
        ))
    }
}

/// `401` with the MCP authorization challenge: `WWW-Authenticate: Bearer
/// resource_metadata="…"` plus `error="invalid_token"` when a token was
/// presented but not accepted.
fn challenge(app: &App, error: Option<&str>) -> Response {
    let mut response = AppError::Unauthorized.into_response();
    let mut value = format!(
        "Bearer resource_metadata=\"{}\"",
        oauth::resource_metadata_url(app.config())
    );
    if let Some(error) = error {
        value.push_str(&format!(", error=\"{error}\""));
    }
    if let Ok(v) = HeaderValue::from_str(&value) {
        response.headers_mut().insert(WWW_AUTHENTICATE, v);
    }
    response
}

/// Authenticates `/mcp`: OAuth access tokens (`zoa_…`) via the built-in
/// authorization server, everything else as API or bootstrap token. Device
/// tokens of the app are only for `/api`.
async fn authenticate(app: &App, headers: &HeaderMap) -> Result<Principal, Response> {
    let token = match bearer_token(headers) {
        Ok(Some(token)) => token,
        Ok(None) => return Err(challenge(app, None)),
        Err(_) => return Err(challenge(app, Some("invalid_request"))),
    };
    let found = if token.starts_with(oauth::ACCESS_TOKEN_PREFIX) {
        oauth::authenticate_access(app, token).await
    } else {
        app.authenticate_token(token).await
    };
    match found {
        Ok(Some(principal)) if !matches!(principal.kind, PrincipalKind::Device { .. }) => {
            Ok(principal)
        }
        Ok(_) => Err(challenge(app, Some("invalid_token"))),
        Err(e) => Err(e.into_response()),
    }
}

async fn handle_post(
    State(app): State<App>,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    if let Err(e) = check_origin(&app, &headers) {
        return e.into_response();
    }
    let principal = match authenticate(&app, &headers).await {
        Ok(p) => p,
        Err(response) => return response,
    };
    if let Some(version) = headers.get("mcp-protocol-version") {
        let supported = version
            .to_str()
            .is_ok_and(|v| SUPPORTED_VERSIONS.contains(&v));
        if !supported {
            let message = format!(
                "Nicht unterstützte MCP-Protokollversion. Unterstützt: {}",
                SUPPORTED_VERSIONS.join(", ")
            );
            return (
                StatusCode::BAD_REQUEST,
                Json(rpc_error(Value::Null, codes::INVALID_REQUEST, message)),
            )
                .into_response();
        }
    }
    let body = match body {
        Ok(b) => b,
        Err(rejection) if rejection.status() == StatusCode::PAYLOAD_TOO_LARGE => {
            return AppError::PayloadTooLarge("Die Anfrage ist zu groß".into()).into_response()
        }
        Err(rejection) => return AppError::bad_request(rejection.body_text()).into_response(),
    };
    let message: Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(rpc_error(
                    Value::Null,
                    codes::PARSE_ERROR,
                    format!("Ungültiges JSON: {e}"),
                )),
            )
                .into_response()
        }
    };

    let source = principal.mcp_source();
    let user_id = principal.user_id;
    let reply = match message {
        Value::Array(items) if items.is_empty() => Some(rpc_error(
            Value::Null,
            codes::INVALID_REQUEST,
            "Leerer Batch",
        )),
        Value::Array(items) => {
            let mut responses = Vec::new();
            for item in items {
                if let Some(r) = handle_message(&app, &source, user_id, item).await {
                    responses.push(r);
                }
            }
            (!responses.is_empty()).then_some(Value::Array(responses))
        }
        single => handle_message(&app, &source, user_id, single).await,
    };
    match reply {
        Some(body) => Json(body).into_response(),
        None => StatusCode::ACCEPTED.into_response(),
    }
}

/// Handles one message; `None` for notifications and client responses.
async fn handle_message(
    app: &App,
    source: &Source,
    user_id: Uuid,
    message: Value,
) -> Option<Value> {
    let Value::Object(obj) = message else {
        return Some(rpc_error(
            Value::Null,
            codes::INVALID_REQUEST,
            "Eine JSON-RPC-Nachricht muss ein Objekt sein",
        ));
    };
    let id = obj.get("id").cloned();
    let valid_id = matches!(id, Some(Value::String(_)) | Some(Value::Number(_)));
    let reply_id = if valid_id {
        id.clone().unwrap()
    } else {
        Value::Null
    };
    if obj.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return Some(rpc_error(
            reply_id,
            codes::INVALID_REQUEST,
            "jsonrpc muss \"2.0\" sein",
        ));
    }
    let Some(method) = obj.get("method") else {
        // A response from the client (we never send requests): ignore.
        if id.is_some() && (obj.contains_key("result") || obj.contains_key("error")) {
            return None;
        }
        return Some(rpc_error(reply_id, codes::INVALID_REQUEST, "method fehlt"));
    };
    let Some(method) = method.as_str() else {
        return Some(rpc_error(
            reply_id,
            codes::INVALID_REQUEST,
            "method muss ein Text sein",
        ));
    };
    let params = obj.get("params").cloned().unwrap_or(Value::Null);
    match id {
        // Notification (initialized, cancelled …): nothing to answer.
        None => None,
        Some(_) if !valid_id => Some(rpc_error(
            Value::Null,
            codes::INVALID_REQUEST,
            "id muss ein Text oder eine Zahl sein",
        )),
        Some(id) => Some(handle_request(app, source, user_id, id, method, params).await),
    }
}

async fn handle_request(
    app: &App,
    source: &Source,
    user_id: Uuid,
    id: Value,
    method: &str,
    params: Value,
) -> Value {
    if !(params.is_null() || params.is_object()) {
        return rpc_error(id, codes::INVALID_PARAMS, "params muss ein Objekt sein");
    }
    match method {
        "initialize" => {
            let requested = params.get("protocolVersion").and_then(Value::as_str);
            let version = requested
                .filter(|v| SUPPORTED_VERSIONS.contains(v))
                .unwrap_or(PROTOCOL_VERSION);
            rpc_result(
                id,
                json!({
                    "protocolVersion": version,
                    "capabilities": {
                        "tools": {"listChanged": false},
                        "resources": {"listChanged": false},
                    },
                    "serverInfo": {
                        "name": "zunder",
                        "title": "Zunder",
                        "version": env!("CARGO_PKG_VERSION"),
                    },
                    "instructions": INSTRUCTIONS,
                }),
            )
        }
        "ping" => rpc_result(id, json!({})),
        "tools/list" => rpc_result(id, tools::list()),
        "resources/list" => rpc_result(id, card::list()),
        "resources/templates/list" => rpc_result(id, json!({"resourceTemplates": []})),
        "resources/read" => {
            let Some(uri) = params.get("uri").and_then(Value::as_str) else {
                return rpc_error(id, codes::INVALID_PARAMS, "params.uri fehlt");
            };
            match card::read(app.config(), uri) {
                Some(result) => rpc_result(id, result),
                None => rpc_error(
                    id,
                    codes::RESOURCE_NOT_FOUND,
                    format!("Unbekannte Ressource: {uri}"),
                ),
            }
        }
        "tools/call" => {
            let Some(name) = params.get("name").and_then(Value::as_str) else {
                return rpc_error(id, codes::INVALID_PARAMS, "params.name fehlt");
            };
            let args = match params.get("arguments") {
                None | Some(Value::Null) => Map::new(),
                Some(Value::Object(map)) => map.clone(),
                Some(_) => {
                    return rpc_error(
                        id,
                        codes::INVALID_PARAMS,
                        "params.arguments muss ein Objekt sein",
                    )
                }
            };
            match tools::call(app, source.clone(), user_id, name, args).await {
                Some(result) => rpc_result(id, result),
                None => rpc_error(
                    id,
                    codes::INVALID_PARAMS,
                    format!("Unbekanntes Werkzeug: {name}"),
                ),
            }
        }
        other => rpc_error(
            id,
            codes::METHOD_NOT_FOUND,
            format!("Unbekannte Methode: {other}"),
        ),
    }
}
