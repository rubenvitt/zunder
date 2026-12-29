//! Tool definitions (names, descriptions, input schemas, annotations).
//!
//! Names and schemas are contract (implementation contract section 4) and
//! frozen by the snapshot test `tests/snapshots/mcp_tools.json`.
//!
//! Schemas avoid top-level `oneOf`/`anyOf`, which several clients reject;
//! "`task_id` or `clickup_id`" is described in words and checked at runtime.

use crate::week_focus::MAX_WEEK_FOCUS_CHARS;
use serde_json::{json, Map, Value};
use zunder_core::ask::{
    MAX_ANSWER_CHARS, MAX_ASK_CONTEXT_CHARS, MAX_ASK_DECISIONS, MAX_ASK_DECISION_CHARS,
    MAX_ASK_DESCRIPTION_CHARS, MAX_ASK_DOCUMENT_CHARS, MAX_ASK_DOCUMENT_TITLE_CHARS,
    MAX_ASK_HEADER_CHARS, MAX_ASK_LABEL_CHARS, MAX_ASK_NOTES, MAX_ASK_NOTE_CHARS, MAX_ASK_OPTIONS,
    MAX_ASK_QUESTIONS, MAX_ASK_QUESTION_CHARS, MAX_QUESTION_ATTACHMENTS, MIN_ASK_OPTIONS,
};
use zunder_core::defer::FREE_DEFERRALS;
use zunder_core::model::{MAX_DEFERRALS, MAX_TASK_PR_URLS};
use zunder_core::{
    AreaState, ForWhom, GoalState, PhoenixRole, ProjectKind, ProjectStatus, ProjectView,
    RecurrenceFrom, RecurrenceUnit, TaskStatus, TaskType, WeekdayCode, Weight,
};

/// One tool.
pub struct ToolDef {
    pub name: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub input_schema: Value,
    pub read_only: bool,
    pub destructive: bool,
    pub idempotent: bool,
}

impl ToolDef {
    /// The entry in the `tools/list` result.
    pub fn to_json(&self) -> Value {
        let mut annotations = json!({
            "title": self.title,
            "readOnlyHint": self.read_only,
            "openWorldHint": false,
        });
        if !self.read_only {
            annotations["destructiveHint"] = json!(self.destructive);
            annotations["idempotentHint"] = json!(self.idempotent);
        }
        let mut tool = json!({
            "name": self.name,
            "title": self.title,
            "description": self.description,
            "inputSchema": self.input_schema,
            "annotations": annotations,
        });
        if super::card::TOOLS.contains(&self.name) {
            tool["_meta"] = json!({"ui": {"resourceUri": super::card::URI}});
        } else if super::card::APP_ONLY.contains(&self.name) {
            tool["_meta"] = json!({"ui": {"resourceUri": super::card::URI, "visibility": ["app"]}});
        }
        tool
    }

    /// Property names allowed by the input schema.
    pub fn properties(&self) -> impl Iterator<Item = &str> {
        self.input_schema["properties"]
            .as_object()
            .into_iter()
            .flat_map(|p| p.keys().map(String::as_str))
    }

    /// Required property names.
    pub fn required(&self) -> impl Iterator<Item = &str> {
        self.input_schema["required"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
    }
}

// ----- schema fragments ------------------------------------------------------

fn string(description: &str) -> Value {
    json!({"type": "string", "description": description})
}

fn nullable_string(description: &str) -> Value {
    json!({"type": ["string", "null"], "description": description})
}

fn boolean(description: &str) -> Value {
    json!({"type": "boolean", "description": description})
}

fn integer(description: &str, min: u64, max: u64, default: u64) -> Value {
    json!({
        "type": "integer",
        "description": description,
        "minimum": min,
        "maximum": max,
        "default": default,
    })
}

fn enumeration(codes: Vec<&'static str>, description: &str) -> Value {
    json!({"type": "string", "enum": codes, "description": description})
}

fn enum_list(codes: Vec<&'static str>, description: &str) -> Value {
    json!({
        "type": "array",
        "items": {"type": "string", "enum": codes},
        "description": description,
    })
}

fn location() -> Value {
    json!({
        "type": "object",
        "description": "Stelle der Aufgabe: {\"kind\":\"inbox\"}, {\"kind\":\"loose\"}, \
            {\"kind\":\"area\",\"id\":<Bereichs-ID>} oder {\"kind\":\"project\",\"id\":<Projekt-ID>}. \
            IDs liefert list_structure.",
        "properties": {
            "kind": {"type": "string", "enum": ["inbox", "loose", "area", "project"]},
            "id": {"type": "string", "description": "ID des Bereichs bzw. Projekts (nur bei area/project)."},
        },
        "required": ["kind"],
        "additionalProperties": false,
    })
}

fn links() -> Value {
    json!({
        "type": "array",
        "description": "Externe Links; ersetzt die ganze Liste.",
        "items": {
            "type": "object",
            "properties": {
                "url": {"type": "string", "description": "Absolute URL (beliebiges Schema)."},
                "title": {"type": "string", "description": "Optionaler Anzeigetext."},
            },
            "required": ["url"],
            "additionalProperties": false,
        },
    })
}

fn vault_links() -> Value {
    json!({
        "type": "array",
        "description": "Verweise auf Notizen im Obsidian-Vault (Pfade oder obsidian://-URIs); ersetzt die ganze Liste.",
        "items": {"type": "string", "minLength": 1},
    })
}

fn pr_urls(nullable: bool) -> Value {
    json!({
        "type": if nullable { json!(["array", "null"]) } else { json!("array") },
        "description": format!(
            "Weitere PRs dieser Aufgabe, z. B. in anderen Repos; pr_url bleibt der Haupt-PR. \
             http(s)-URLs, verschieden, höchstens {MAX_TASK_PR_URLS}; ersetzt die ganze Liste.{}",
            if nullable { " [] oder null entfernt alle." } else { "" }
        ),
        "items": {"type": "string", "minLength": 1},
    })
}

fn blocked_by(nullable: bool) -> Value {
    json!({
        "type": if nullable { json!(["array", "null"]) } else { json!("array") },
        "description": format!(
            "Aufgaben, die vorher erledigt sein müssen (IDs, Kennungen wie „ZUN-42“ oder ClickUp-IDs); \
             ersetzt die ganze Liste.{} Die Gegenrichtung („blocks“) ergibt sich daraus. Eine Aufgabe \
             kann nicht sich selbst und nicht gegenseitig mit einer anderen blockieren.",
            if nullable { " [] oder null entfernt alle." } else { "" }
        ),
        "items": {"type": "string", "minLength": 1},
    })
}

fn phoenix() -> Value {
    json!({
        "type": ["object", "null"],
        "description": "Phönix-Markierung oder null zum Entfernen.",
        "properties": {
            "role": {"type": "string", "enum": PhoenixRole::codes()},
            "fire": {"type": "string", "description": "Feuer als ISO-Woche JJJJ-Www, z. B. 2026-W45."},
        },
        "required": ["role", "fire"],
        "additionalProperties": false,
    })
}

fn recurrence(nullable: bool) -> Value {
    json!({
        "type": if nullable { json!(["object", "null"]) } else { json!("object") },
        "description": format!(
            "Rhythmus einer wiederkehrenden Aufgabe; braucht due und geht nur an Aufgaben ohne \
             parent_id. Beispiele: jeden Freitag {{\"every\":1,\"unit\":\"week\",\"weekdays\":[\"fr\"],\"from\":\"due\"}}, \
             jeden Monatsletzten {{\"every\":1,\"unit\":\"month\",\"day\":\"last\",\"from\":\"due\"}}, \
             3 Monate nach Erledigung {{\"every\":3,\"unit\":\"month\",\"from\":\"done\"}}. \
             Wird die Aufgabe erledigt oder verworfen, legt der Server die nächste Instanz an \
             (mit neuer Fälligkeit, ohne Unteraufgaben und Kommentare).{}",
            if nullable { " null beendet die Serie." } else { "" }
        ),
        "properties": {
            "every": {
                "type": "integer",
                "minimum": 1,
                "maximum": 999,
                "description": "Abstand in Einheiten (1–999).",
            },
            "unit": {
                "type": "string",
                "enum": RecurrenceUnit::codes(),
                "description": "Einheit: day, week, month oder year.",
            },
            "from": {
                "type": "string",
                "enum": RecurrenceFrom::codes(),
                "description": "Anker: due = fester Kalender ab der Fälligkeit (verpasste Termine \
                    werden übersprungen, die nächste Instanz liegt nicht vor heute); done = every \
                    Einheiten nach der Erledigung.",
            },
            "weekdays": {
                "type": "array",
                "items": {"type": "string", "enum": WeekdayCode::codes()},
                "minItems": 1,
                "uniqueItems": true,
                "description": "Nur bei unit week: Wochentage (mo, tu, we, th, fr, sa, su).",
            },
            "day": {
                "oneOf": [
                    {"type": "integer", "minimum": 1, "maximum": 31},
                    {"type": "string", "const": "last"},
                    {"type": "string", "const": "last_workday"},
                ],
                "description": "Nur bei unit month und year: Tag des Monats 1–31 (in kürzeren \
                    Monaten der letzte), \"last\" (immer der Monatsletzte) oder \"last_workday\" \
                    (letzter Werktag Mo–Fr; fällt der Monatsletzte aufs Wochenende, der Freitag \
                    davor; Feiertage zählen nicht). Bei year gilt er \
                    im Monat des Ankers: bei from due im Monat der Fälligkeit (etwa day 28 für \
                    jeden 28.02. oder \"last\" für jeden Februarletzten), bei from done im Monat \
                    der Erledigung. Fehlt er, gilt bei from due der Tag der Fälligkeit, bei from \
                    done der Tag der Erledigung.",
            },
        },
        "required": ["every", "unit", "from"],
        "additionalProperties": false,
    })
}

fn object(properties: Vec<(&str, Value)>, required: &[&str]) -> Value {
    let mut props = Map::new();
    for (name, schema) in properties {
        props.insert(name.to_owned(), schema);
    }
    json!({
        "type": "object",
        "properties": props,
        "required": required,
        "additionalProperties": false,
    })
}

const DUE: &str = "Fälligkeit: Datum JJJJ-MM-TT oder RFC-3339-Zeitpunkt mit Offset.";
const REMIND_AT: &str = "Erinnerung als RFC-3339-Zeitpunkt mit Offset.";
const STATUS: &str =
    "Status: open, in_progress, feedback (wartet auf Antwort des Menschen), review (PR wartet \
    auf Review; braucht review_confidence: high), blocked, done, dropped. feedback und review nur \
    in Dev-Projekten.";
const TYPE: &str = "Typ: aufgabe (Standard), bug oder feature (nur in Dev-Projekten).";
const UNDATED_ACK: &str = "Bewusst ohne Fälligkeit: true markiert die Aufgabe jetzt als \
    „bewusst undatiert“ (erneut true erneuert die Markierung), damit eine Deadline-Prüfung sie \
    überspringt; false entfernt die Markierung. Gespeichert wird der Zeitpunkt der Entscheidung.";

const WEIGHT: &str = "Gewicht nach Covey (optional): brand = wichtig und dringlich (heute tun), \
    glut = wichtig, nicht dringlich (einplanen, darf rutschen, nicht verlieren), rauch = dringlich \
    nur fürs System oder für andere, selbst nicht wichtig (kurz halten, hinterfragen, zurückgeben \
    oder ablehnen), asche = weder noch (darf liegen bleiben, streichen ist in Ordnung).";
const FOR_WHOM: &str = "Für wen (optional), gemeint ist: Wer wartet, wenn es sich verschiebt? \
    Nicht, wem es nützt. mich = niemand (still verschiebbar), uns = Partnerschaft oder Haushalt \
    (absprechen), andere = jemand hat eine Zusage und wartet darauf (wer verschiebt, sagt \
    Bescheid).";

const GOAL_ID: &str = "Ziel der Aufgabe (ID aus list_goals). Unteraufgaben ohne eigenes Ziel \
    zählen für das Ziel ihrer Wurzelaufgabe. Jede neue Aufgabe bekommt ihr Ziel ausdrücklich.";
const GOAL_ID_NULLABLE: &str = "Ziel der Aufgabe (ID aus list_goals); null entfernt es. \
    Unteraufgaben ohne eigenes Ziel zählen für das Ziel ihrer Wurzelaufgabe.";
const PLANNED_ON: &str = "Tag, für den die Aufgabe eingeplant ist (JJJJ-MM-TT). Den ganzen Tag \
    legt plan_day fest; einzeln setzen nur in Ausnahmen.";
const DAY_RANK: &str = "Reihenfolge innerhalb des geplanten Tages (Text, aufsteigend sortiert). \
    Setzt plan_day selbst.";

const SESSION_URL: &str = "Link zum laufenden Chat des Agenten (http/https), z. B. \
    https://claude.ai/code/session_…. Setzen, wenn der Agent eine teilbare Chat-URL hat.";
const ASK_SUMMARY: &str = "Kurzfassung der offenen Rückfrage, eine Zeile, höchstens 120 Zeichen. \
    Pflicht, wenn status auf feedback wechselt; ersetzt nie die Frage im Kommentar. Mit questions \
    oder approval optional: ohne sie setzt der Server die erste Frage bzw. „Entwurf freigeben: \
    <Titel>“ (gekürzt).";

const ANSWER_QUESTION: &str = "Nur für die Aufgaben-Karte (MCP Apps): Der Mensch beantwortet dort \
    die neueste strukturierte Rückfrage einer Aufgabe im Status feedback. Ein Agent ruft dieses \
    Werkzeug nie selbst auf und antwortet nie an Stelle des Menschen; er fragt und wartet \
    (answer_wait). Schreibt den Antwort-Kommentar mit answers und setzt die Aufgabe auf in_progress.";

const QUESTIONS: &str = "Strukturierte Rückfrage (nur zusammen mit status: feedback): 1–4 Fragen \
    mit je 2–6 Antwortmöglichkeiten, optional eine empfohlen. Der Server schreibt daraus im selben \
    Aufruf den Frage-Kommentar (lesbarer Text plus Struktur, Autor wie bei add_comment), ein \
    add_comment vorher entfällt. Bevorzugen, sobald es greifbare Optionen gibt. Eine eigene \
    Antwort in Worten kann der Mensch immer geben, sie ist keine Option.";

const APPROVAL: &str = "Freigabe eines Entwurfs (nur zusammen mit status: feedback; statt oder \
    neben questions): document mit title und dem Entwurf selbst als markdown (nie nur ein lokaler \
    Pfad, den der Mensch nicht öffnen kann) und/oder einem erreichbaren http(s)-Link url; eigene \
    Entscheidungen des Agenten einzeln als decisions (der Mensch nickt jede ab oder verlangt eine \
    Änderung), reine Hinweise als notes. Der Server schreibt den Frage-Kommentar wie bei \
    questions; der Entwurf steht nur in der Struktur, nicht im Kommentartext.";

const QUESTION_ATTACHMENTS: &str = "Anhänge zur Frage (optional, selten): attachment_id aus \
    upload_attachment, z. B. ein Screenshot des Fehlers, um den es geht. Nur wenn die Frage ohne \
    Bild schlechter zu beantworten ist.";

const OPTION_ATTACHMENT: &str = "Anhang, der genau diese Option zeigt (optional, selten): \
    attachment_id aus upload_attachment, z. B. ein Screenshot oder Mockup je Layout-Variante. \
    Nur wenn sich die Varianten in Worten nicht klar unterscheiden lassen.";

const UPLOAD_ATTACHMENT: &str = "Legt einen Anhang für eine strukturierte Rückfrage an: einen \
    Screenshot (kind: image; PNG, JPEG, GIF oder WebP, höchstens 10 MB) oder ein klickbares Mockup \
    (kind: mockup; eine einzelne HTML-Datei, CSS und JS inline, Bilder nur als data:-URL, kein \
    Netz, höchstens 1 MB). Die gelieferte attachment_id danach in questions[].attachments (zur \
    Frage) oder questions[].options[].attachment (zu einer Option) von update_task bzw. \
    create_task mit status: feedback angeben.\n\n\
    SPARSAM: Anhänge sind optional und die Ausnahme. Nur verwenden, wenn der Mensch die Frage \
    ohne Bild schlechter beantworten kann (UI-Varianten vergleichen, einen sichtbaren Fehler \
    zeigen, ein Layout abstimmen) und der Aufwand gerechtfertigt ist. Ein Screenshot, den es \
    schon gibt, ist billig; ein Mockup eigens zu bauen lohnt nur, wenn Worte und Screenshots die \
    Varianten nicht klar machen. Nichts anhängen, was ein Satz erklärt.\n\n\
    Bytes übertragen: Liegt die Datei auf der Platte, ohne html und data_base64 aufrufen und \
    upload.command im Terminal ausführen, vorher FILE=<Pfad> setzen (gültig 1 Std.): so laufen \
    die Bytes nicht durch das Modell. Ohne Terminal: html (Mockup als Text) oder data_base64 \
    (kleines Bild, höchstens 2 MB). Mockups laufen abgeschottet; Skripte gehen nur im Browser, \
    nicht in der App. Klickbarkeit daher möglichst mit reinem HTML/CSS bauen (details/summary, \
    :target, :checked), Skripte nur als Zugabe.\n\n\
    Zunder bewahrt Anhänge nur bis zur Antwort auf und löscht sie dann, ebenso bei einer neuen \
    Rückfrage oder wenn die Aufgabe feedback verlässt; nie verwendete nach einem Tag. Jede \
    Rückfrage braucht eigene Anhänge.";

const CONTEXT: &str = "Begründung und Hintergrund zur strukturierten Rückfrage (Markdown, \
    optional, nur mit questions oder approval). Die Oberfläche zeigt ihn eingeklappt.";

const WAITING_ON: &str = "Wartet auf (optional): wer gerade die Entscheidung hat, ein Name wie \
    „Anna“ (getrimmt, höchstens 500 Zeichen; leer wie null). Setzen macht eine offene Aufgabe \
    blocked; wird der Name entfernt und blockiert sonst nichts, wird sie wieder open. \
    Zurückgeben einer Rauch-Aufgabe: waiting_on setzen und eine Erinnerung (remind_at) zum \
    Nachfragen.";

/// An optional code, nullable for update_task.
fn optional_code(codes: Vec<&'static str>, description: &str, nullable: bool) -> Value {
    if nullable {
        let mut all: Vec<Value> = codes.into_iter().map(Value::from).collect();
        all.push(Value::Null);
        json!({
            "type": ["string", "null"],
            "enum": all,
            "description": format!("{description} null entfernt den Wert."),
        })
    } else {
        enumeration(codes, description)
    }
}

fn task_ref() -> Vec<(&'static str, Value)> {
    vec![
        (
            "task_id",
            string("ID der Aufgabe oder ihre Kennung wie „ZUN-42“. Alternativ clickup_id angeben."),
        ),
        (
            "clickup_id",
            string("ClickUp-ID einer importierten Aufgabe (statt task_id)."),
        ),
    ]
}

/// The idempotency key of create_task.
fn client_ref() -> Value {
    json!({
        "type": "string",
        "minLength": 1,
        "maxLength": 128,
        "pattern": "^[A-Za-z0-9_.:-]+$",
        "description": "Optionaler Idempotenzschlüssel des Aufrufers (1–128 Zeichen aus \
            A–Z, a–z, 0–9, _, ., : und -), z. B. „cockpit-capture:mail:42“. Eindeutig je Nutzer \
            und auf Dauer: Ein zweiter create_task mit demselben Schlüssel legt nichts an, sondern \
            liefert die zuerst angelegte Aufgabe (existing: true, die übrigen Parameter werden \
            dann nicht beachtet; deleted: true, falls sie inzwischen gelöscht ist). Ohne \
            client_ref legt jeder Aufruf eine neue Aufgabe an.",
    })
}

/// `review_confidence` of create_task and update_task.
fn review_confidence() -> (&'static str, Value) {
    (
        "review_confidence",
        enumeration(
            vec!["high", "medium", "low"],
            "Wie sicher bist du, dass die Aufgabe reif fürs Review ist? Pflicht beim Wechsel auf \
             status: review; nur high lässt ihn zu, sonst kommt review_unsure und nichts ändert \
             sich. high heißt: Auftrag vollständig umgesetzt, Prüfungen wirklich gelaufen und \
             grün, keine offenen Fragen oder Zweifel (oder der Mensch verlangt den Wechsel \
             ausdrücklich). Ehrlich angeben: Bei Zweifeln in_progress behalten oder mit status: \
             feedback fragen.",
        ),
    )
}

/// A structured question (`questions`, `approval`, `context`), shared by
/// create_task and update_task; the server builds the comment field `ask`.
fn ask_params() -> Vec<(&'static str, Value)> {
    let option = json!({
        "type": "object",
        "properties": {
            "label": {
                "type": "string",
                "maxLength": MAX_ASK_LABEL_CHARS,
                "description": "Die Antwort, kurz; je Frage eindeutig.",
            },
            "description": {
                "type": "string",
                "maxLength": MAX_ASK_DESCRIPTION_CHARS,
                "description": "Was die Wahl bedeutet oder kostet (optional).",
            },
            "attachment": {"type": "string", "description": OPTION_ATTACHMENT},
        },
        "required": ["label"],
        "additionalProperties": false,
    });
    let question = json!({
        "type": "object",
        "properties": {
            "header": {
                "type": "string",
                "maxLength": MAX_ASK_HEADER_CHARS,
                "description": "Kurzer Titel der Frage, z. B. „Backend“ (optional).",
            },
            "question": {
                "type": "string",
                "maxLength": MAX_ASK_QUESTION_CHARS,
                "description": "Die Frage, ein Satz.",
            },
            "options": {
                "type": "array",
                "minItems": MIN_ASK_OPTIONS,
                "maxItems": MAX_ASK_OPTIONS,
                "items": option,
            },
            "recommended": {
                "type": "integer",
                "minimum": 0,
                "description": "Index der empfohlenen Option (ab 0, optional); die Oberfläche wählt sie vor.",
            },
            "multi": {
                "type": "boolean",
                "description": "Mehrere Optionen wählbar (Standard false).",
            },
            "attachments": {
                "type": "array",
                "maxItems": MAX_QUESTION_ATTACHMENTS,
                "items": {"type": "string"},
                "description": QUESTION_ATTACHMENTS,
            },
        },
        "required": ["question", "options"],
        "additionalProperties": false,
    });
    let approval = json!({
        "type": "object",
        "description": APPROVAL,
        "properties": {
            "document": {
                "type": "object",
                "properties": {
                    "title": {
                        "type": "string",
                        "maxLength": MAX_ASK_DOCUMENT_TITLE_CHARS,
                        "description": "Titel des Entwurfs, z. B. „ADR-0129 Freigaben je Server“.",
                    },
                    "markdown": {
                        "type": "string",
                        "maxLength": MAX_ASK_DOCUMENT_CHARS,
                        "description": "Der Entwurf selbst (Markdown).",
                    },
                    "url": {
                        "type": "string",
                        "description": "Erreichbarer http(s)-Link zum Entwurf (statt oder neben markdown).",
                    },
                },
                "required": ["title"],
                "additionalProperties": false,
            },
            "decisions": {
                "type": "array",
                "maxItems": MAX_ASK_DECISIONS,
                "description": "Eigene Entscheidungen des Agenten im Entwurf, je eine zum Abnicken.",
                "items": {
                    "type": "object",
                    "properties": {
                        "text": {"type": "string", "maxLength": MAX_ASK_DECISION_CHARS},
                    },
                    "required": ["text"],
                    "additionalProperties": false,
                },
            },
            "notes": {
                "type": "array",
                "maxItems": MAX_ASK_NOTES,
                "description": "Reine Hinweise ohne Entscheidung.",
                "items": {"type": "string", "maxLength": MAX_ASK_NOTE_CHARS},
            },
        },
        "required": ["document"],
        "additionalProperties": false,
    });
    vec![
        (
            "questions",
            json!({
                "type": "array",
                "minItems": 1,
                "maxItems": MAX_ASK_QUESTIONS,
                "description": QUESTIONS,
                "items": question,
            }),
        ),
        ("approval", approval),
        (
            "context",
            json!({"type": "string", "maxLength": MAX_ASK_CONTEXT_CHARS, "description": CONTEXT}),
        ),
    ]
}

/// Settable task fields shared by create_task and update_task.
fn task_fields(nullable: bool) -> Vec<(&'static str, Value)> {
    let text = |d: &str| {
        if nullable {
            nullable_string(&format!("{d} null entfernt den Wert."))
        } else {
            string(d)
        }
    };
    vec![
        ("description", text("Beschreibung (Markdown).")),
        ("type", enumeration(TaskType::codes(), TYPE)),
        ("status", enumeration(TaskStatus::codes(), STATUS)),
        ("due", text(DUE)),
        ("remind_at", text(REMIND_AT)),
        ("links", links()),
        ("vault_links", vault_links()),
        ("phoenix", phoenix()),
        ("weight", optional_code(Weight::codes(), WEIGHT, nullable)),
        (
            "for_whom",
            optional_code(ForWhom::codes(), FOR_WHOM, nullable),
        ),
        (
            "waiting_on",
            if nullable {
                nullable_string(&format!("{WAITING_ON} null entfernt den Wert."))
            } else {
                string(WAITING_ON)
            },
        ),
        ("recurrence", recurrence(nullable)),
        ("blocked_by", blocked_by(nullable)),
        (
            "goal_id",
            if nullable {
                nullable_string(GOAL_ID_NULLABLE)
            } else {
                string(GOAL_ID)
            },
        ),
        ("planned_on", text(PLANNED_ON)),
        ("day_rank", text(DAY_RANK)),
        ("plan", text("Plan (Markdown), z. B. aus dem Dev-Modus.")),
        ("branch", text("Git-Branch der Umsetzung.")),
        ("pr_url", text("URL des Pull Requests (http/https).")),
        ("pr_urls", pr_urls(nullable)),
        ("session_url", text(SESSION_URL)),
        ("ask_summary", text(ASK_SUMMARY)),
        (
            "undated_ack",
            if nullable {
                json!({
                    "type": ["boolean", "null"],
                    "description": format!("{UNDATED_ACK} null wie false."),
                })
            } else {
                boolean(UNDATED_ACK)
            },
        ),
    ]
}

/// `description_patch`/`plan_patch` of update_task (ZUN-69).
fn text_patch(field: &str) -> Value {
    json!({
        "type": "array",
        "minItems": 1,
        "description": format!(
            "Ändert {field} gezielt statt ganz: Schritte nacheinander auf den aktuellen Stand \
             angewandt, gespeichert nur, wenn alle greifen. replace ersetzt old (muss genau \
             einmal vorkommen) durch new; append hängt text als neuen Absatz an. Verfehlt ein \
             Anker, kommt der Fehler patch_miss und nichts ändert sich. Nicht zusammen mit \
             {field} im selben Aufruf. Bevorzugen, wenn nur ein Teil sich ändert (etwa \
             „## Notizen“ anhängen)."
        ),
        "items": {
            "type": "object",
            "properties": {
                "op": {"type": "string", "enum": ["replace", "append"]},
                "old": {"type": "string", "minLength": 1, "description": "Nur replace: der zu ersetzende Text, genau so wie er jetzt dasteht."},
                "new": {"type": "string", "description": "Nur replace: der neue Text (leer löscht old)."},
                "text": {"type": "string", "description": "Nur append: der anzuhängende Text."},
            },
            "required": ["op"],
            "additionalProperties": false,
        },
    })
}

fn with(
    mut base: Vec<(&'static str, Value)>,
    more: Vec<(&'static str, Value)>,
) -> Vec<(&'static str, Value)> {
    base.extend(more);
    base
}

const DEFER_TASK: &str = "Verschiebt eine Aufgabe auf später („Heute nicht“) und zählt mit \
    (deferrals, Verschiebungs-Counter der Phönix-Progression). Eine Fälligkeit vor dem Zieltag \
    rückt auf ihn (eine Uhrzeit bleibt), ebenso eine frühere Erinnerung; eine Aufgabe ganz ohne \
    Datum bekommt den Zieltag als Fälligkeit. Ist die Aufgabe für einen früheren Tag eingeplant \
    (planned_on), wandert der Plan mit auf den Zieltag, auch wenn Fälligkeit und Erinnerung schon \
    später liegen (das zählt dann ebenfalls). Liegt alles schon auf oder nach dem Zieltag, ändert \
    sich nichts. Zweimal verschieben geht ohne Weiteres; der dritte Aufschub ist eine Entscheidung \
    und wird ohne force abgelehnt (Fehler decision_due): den Nutzer fragen, ob die Aufgabe gestrichen \
    (update_task status dropped), neu geschnitten (Titel oder Beschreibung schärfen oder \
    decompose_task, dann deferrals 0) oder ruhen gelassen wird (due null, undated_ack true, \
    deferrals 0).";

const WEEK_BALANCE: &str = "Wochenbilanz: zählt die in einer ISO-Woche erledigten Aufgaben \
    (Status done, Unteraufgaben eingeschlossen, verworfene nicht, Dev-Projekte ausgenommen) nach \
    Gewicht und nach Für wen, so wie der Wochenspiegel der Oberfläche. Maßgeblich ist der \
    Kalendertag der Statusänderung (status_changed_at) in der Zeitzone des Servers, Montag bis \
    Sonntag. Ergebnis: week, from und to (Montag und Sonntag, JJJJ-MM-TT), total, by_weight \
    (brand, glut, rauch, asche, none = ohne Gewicht) und by_for_whom (mich, uns, andere, none = \
    ohne Angabe). Für Wochenrückblick und Feuer-Review: sachlich spiegeln, nicht bewerten.";

const SET_WEEK_FOCUS: &str = "Fokus der Woche setzen: Laterne schreibt hier den Fokus (das \
    Feuer-Ziel) der laufenden ISO-Woche, Zunder zeigt ihn in Heute nur an. Es gibt genau einen \
    Fokus, jeder Aufruf überschreibt ihn; text null oder leer löscht ihn. url verlinkt die Woche \
    in Laterne. Heute zeigt den Fokus nur, solange week die laufende Woche in der Zeitzone des \
    Servers ist. Gepflegt wird der Fokus nur in Laterne (Feuer-Notiz der Woche), nicht hier \
    von Hand. Ergebnis: week_focus mit week, text, url, updated_at oder null.";

const LIST_GOALS: &str = "Listet die Ziele mit allen Feldern (id, name, emoji, lead = Leitkennzahl in Worten, \
    lead_per_week = Züge pro Woche für das stille Häkchen, storm = Bezeichnung des Feuersturms, starts_on, ends_on, state, rank). Ziele \
    pflegt Claude (den Feuersturm aus dem Vault), nicht Ruben. Standard nur aktive Ziele, nach \
    Rang; include_closed zeigt auch geschlossene.";

const PLAN_DAY: &str = "Plant einen ganzen Tag: task_ids ist die geordnete Liste (IDs oder Kennungen \
    wie „ZUN-42“), alles darin bekommt planned_on = date und day_rank in dieser Reihenfolge. Der \
    Aufruf bestimmt den ganzen Tag: Nicht geschlossene Aufgaben mit planned_on bis einschließlich \
    date, die nicht in der Liste stehen, verlieren planned_on und day_rank (Liegengebliebenes fällt \
    aus Heute heraus und bleibt an seiner Stelle; fällige Aufgaben stehen weiter in Heute). \
    Erledigte und verworfene Aufgaben behalten ihr planned_on. Eine Glut-Aufgabe für mich gehört \
    bevorzugt nach vorn. Eine leere Liste leert den Plan. Claude plant mit entries statt task_ids: \
    dieselbe geordnete Liste, je Eintrag mit confidence (0–1, ehrlich) und reason (ein Satz, \
    Bezug nennen). Geplant werden nur Einträge ab der Schwelle (Einstellungen, Standard 0,9); die \
    übrigen stehen als Vorschläge mit Begründung unter Heute, Ruben hängt sie mit einem Tipp an. \
    Zunder protokolliert entries und misst am Folgetag, ob Ruben gefolgt ist. task_ids und entries \
    zugleich werden abgelehnt. Ist eine ID oder Kennung unbekannt, eine Aufgabe gelöscht, erledigt \
    oder verworfen oder kommt eine doppelt vor, wird der ganze Aufruf abgelehnt und nichts \
    geschrieben. Ergebnis: date und today (die resultierende Heute-Liste: items in Reihenfolge, \
    focus, has_plan, plan_done), mit entries zusätzlich min_confidence und proposals (die nicht \
    geplanten Einträge).";

const SUGGEST_GOAL: &str = "Schlägt das Ziel einer Aufgabe vor, mit Sicherheit und Begründung. Ziele \
    immer hierüber zuordnen, nicht mit update_task. goal_id ist eine ID aus list_goals (aktiv), \
    „none“ (gehört zu keinem Ziel) oder „unclear“ (nicht zu entscheiden; erlaubt und erwünscht, \
    statt zu raten). confidence (0–1) ehrlich angeben, Pflicht außer bei unclear; reason ist ein \
    Satz und nennt den Bezug, etwa „Titel nennt Steuer, Ziel Finanzen Q1“. Zunder speichert jeden \
    Vorschlag und setzt goal_id nur, wenn die Aufgabe noch kein wirksames Ziel hat (auch nicht über \
    ihre Wurzelaufgabe) und confidence die Schwelle erreicht (Einstellungen, Standard 0,9); ein \
    gesetztes Ziel wird nie überschrieben. Darunter bleibt es ein Hinweis im Aufgabendetail. \
    Ergebnis: applied, min_confidence, proposal und task.";

const GOAL_INPUT: &str = "Input pro Ziel für eine ISO-Woche: je aktivem Ziel done (erledigte Aufgaben \
    mit diesem wirksamen Ziel, Unteraufgaben einzeln, Dev-Projekte eingeschlossen, verworfene nicht), \
    minutes (Flammen-Minuten dieser Woche), timing_minutes (Zeiteinträge aus Timing bzw. r-worktime dieser \
    Woche in den timing_projects des Ziels; null ohne Zuordnung oder wenn der Dienst nicht verfügbar \
    ist) und lead_per_week mit reached (done erreicht lead_per_week). Ergebnis: week, from, to (Montag \
    und Sonntag), timing_status (ok, not_configured, unavailable; dann timing_message), timing_source \
    (timing oder worktime, fehlt ohne Token) und goals mit \
    goal_id, name, emoji. Für Reviews: sachlich spiegeln, nicht bewerten.";

const DONE_LOG: &str = "Logbuch „Erledigt“ für einen Zeitraum, neuester Tag zuerst: je Tag done (an \
    diesem Tag erledigte Aufgaben mit den Flammen-Minuten des Tages), worked (Aufgaben mit Flammen, \
    aber an diesem Tag nicht erledigt) und die Tagessumme minutes. Ohne Dev-Projekte und ohne \
    verworfene Aufgaben; Tage ohne Einträge entfallen. Jeder Eintrag nennt task_id, ref, title, \
    minutes und goal (id, name, emoji des wirksamen Ziels oder null). Standard: die letzten 14 Tage \
    bis heute; höchstens 92 Tage.";

/// Fields of a goal shared by create_goal and update_goal.
fn goal_fields(nullable: bool) -> Vec<(&'static str, Value)> {
    let text = |d: &str| {
        if nullable {
            nullable_string(&format!("{d} null entfernt den Wert."))
        } else {
            string(d)
        }
    };
    vec![
        ("emoji", text("Ein Zeichen (Emoji) neben dem Namen.")),
        (
            "lead",
            text("Leitkennzahl in Worten, z. B. „1 Sichtbarkeits-Zug pro Woche“ oder „3×, 2× in Reisewochen; 15 min zählen voll“."),
        ),
        (
            "lead_per_week",
            if nullable {
                json!({"type": ["integer", "null"], "minimum": 1, "maximum": 99,
                    "description": "Wie viele Züge (erledigte Aufgaben) pro Woche für das stille Häkchen, 1–99. Ausnahmen nur in lead. null entfernt den Wert."})
            } else {
                json!({"type": "integer", "minimum": 1, "maximum": 99,
                    "description": "Wie viele Züge (erledigte Aufgaben) pro Woche für das stille Häkchen, 1–99. Ausnahmen nur in lead."})
            },
        ),
        (
            "storm",
            text("Bezeichnung des Feuersturms, z. B. „Feuersturm 2026-Q4“ (aus dem Vault)."),
        ),
        ("starts_on", text("Erster Tag des Ziels (JJJJ-MM-TT).")),
        ("ends_on", text("Letzter Tag des Ziels (JJJJ-MM-TT).")),
        (
            "rank",
            text("Rangschlüssel für die Reihenfolge der Ziele (Text, aufsteigend)."),
        ),
        (
            "timing_projects",
            json!({
                "type": if nullable { json!(["array", "null"]) } else { json!("array") },
                "description": "Projekte, deren Zeiteinträge auf das Ziel einzahlen: bei Timing Self-Links wie \
                    /projects/123 (auch API-URL oder Nummer), bei r-worktime Pfade wie „Arbeit ▸ Kunde“; \
                    ohne Unterprojekte; soll ein Unterprojekt \
                    mitzählen, steht es selbst in der Liste. Ersetzt die ganze Liste, [] oder null entfernt \
                    sie. Nie das Flammen-Projekt; ein Projekt zählt für höchstens ein aktives Ziel. Claude \
                    pflegt das.",
                "items": {"type": "string", "minLength": 1},
            }),
        ),
    ]
}

/// All tools in a stable order.
pub fn definitions() -> Vec<ToolDef> {
    vec![
        ToolDef {
            name: "filter_tasks",
            title: "Aufgaben filtern",
            description: "Listet Aufgaben nach Filtern. Ohne include_closed werden erledigte und \
                verworfene Aufgaben ausgeblendet, deren Status sich vor mehr als 3 Tagen geändert hat. \
                Gelöschte Aufgaben erscheinen nie. Alle Filter werden mit UND verknüpft. Sortierung \
                (order_by): due = Fälligkeit (ohne Fälligkeit zuletzt), dann Erstellung (Standard); \
                created, updated oder status_changed; reverse kehrt sie um. Mehr als limit Treffer \
                holt man seitenweise mit offset (next_offset im Ergebnis).",
            input_schema: object(
                vec![
                    (
                        "location",
                        enumeration(
                            vec!["inbox", "loose", "area", "project"],
                            "Art der wirksamen Stelle (bei Unteraufgaben die der Wurzelaufgabe).",
                        ),
                    ),
                    (
                        "area_id",
                        string("Nur Aufgaben in diesem Bereich, direkt oder in einem seiner Projekte."),
                    ),
                    ("project_id", string("Nur Aufgaben in diesem Projekt.")),
                    ("status", enum_list(TaskStatus::codes(), "Nur diese Status.")),
                    ("type", enum_list(TaskType::codes(), "Nur diese Typen.")),
                    (
                        "phoenix_role",
                        enumeration(PhoenixRole::codes(), "Nur Aufgaben mit dieser Phönix-Rolle."),
                    ),
                    (
                        "phoenix_fire",
                        string("Nur Aufgaben dieses Feuers (ISO-Woche JJJJ-Www)."),
                    ),
                    (
                        "weight",
                        enum_list(Weight::codes(), "Nur Aufgaben mit diesem Gewicht (brand, glut, rauch, asche)."),
                    ),
                    (
                        "has_weight",
                        boolean("true: nur gewichtete Aufgaben; false: nur ungewichtete (zum Nachtragen)."),
                    ),
                    (
                        "for_whom",
                        enum_list(ForWhom::codes(), "Nur Aufgaben für diese Personen (mich, uns, andere)."),
                    ),
                    (
                        "has_waiting_on",
                        boolean("true: nur Aufgaben, die auf jemanden warten (waiting_on gesetzt); false: nur ohne."),
                    ),
                    (
                        "waiting_on",
                        string("Nur Aufgaben, die auf diese Person warten (Name wie in waiting_on, Groß- und Kleinschreibung egal)."),
                    ),
                    (
                        "min_deferrals",
                        json!({
                            "type": "integer",
                            "minimum": 1,
                            "maximum": MAX_DEFERRALS,
                            "description": format!(
                                "Nur Aufgaben, die mindestens so oft verschoben wurden. Ab {FREE_DEFERRALS} \
                                 steht beim nächsten Aufschub eine Entscheidung an."
                            ),
                        }),
                    ),
                    (
                        "due_before",
                        string("Fällig spätestens an diesem Tag (JJJJ-MM-TT oder RFC 3339, inklusive, Vergleich nach Kalendertag)."),
                    ),
                    (
                        "due_after",
                        string("Fällig frühestens an diesem Tag (JJJJ-MM-TT oder RFC 3339, inklusive, Vergleich nach Kalendertag)."),
                    ),
                    (
                        "goal_id",
                        string("Nur Aufgaben mit diesem wirksamen Ziel (eigenes Ziel, sonst das der Wurzelaufgabe; ID aus list_goals) oder \"none\" für Aufgaben ohne wirksames Ziel, um Lücken zu finden."),
                    ),
                    (
                        "planned_on",
                        string("Nur Aufgaben, die für diesen Tag eingeplant sind (JJJJ-MM-TT)."),
                    ),
                    (
                        "include_closed",
                        boolean("Auch erledigte und verworfene Aufgaben, die älter als 3 Tage sind (Standard false)."),
                    ),
                    (
                        "closed_after",
                        string("Nur erledigte oder verworfene Aufgaben, deren Status sich an oder nach diesem Tag geändert hat (JJJJ-MM-TT, Kalendertag in der Zeitzone des Servers, inklusive; oder RFC-3339-Zeitpunkt). Schließt include_closed ein."),
                    ),
                    (
                        "closed_before",
                        string("Nur erledigte oder verworfene Aufgaben, deren Status sich an oder vor diesem Tag geändert hat (wie closed_after)."),
                    ),
                    (
                        "parent_id",
                        string("Nur direkte Unteraufgaben dieser Aufgabe (ID, Kennung wie „ZUN-42“ oder ClickUp-ID einer importierten Aufgabe)."),
                    ),
                    (
                        "claimed_by",
                        string("Nur Aufgaben mit gültiger Reservierung durch diesen Agenten."),
                    ),
                    (
                        "flame_running",
                        boolean("true: nur Aufgaben mit laufender Flamme (unabhängig von Status und Alter); false: nur ohne."),
                    ),
                    (
                        "has_due",
                        boolean("true: nur Aufgaben mit Fälligkeit; false: nur ohne."),
                    ),
                    (
                        "undated_ack",
                        boolean("true: nur Aufgaben, die als „bewusst undatiert“ markiert sind; false: nur unmarkierte. Für die Deadline-Prüfung: has_due false und undated_ack false."),
                    ),
                    (
                        "recurring",
                        boolean("true: nur wiederkehrende Aufgaben (mit recurrence); false: nur einmalige."),
                    ),
                    (
                        "undated_ack_weeks",
                        json!({
                            "type": "integer",
                            "description": "Wiedervorlage: Eine Markierung „bewusst undatiert“, die älter als so viele Wochen ist, gilt als abgelaufen (wie unmarkiert). Nur zusammen mit undated_ack.",
                            "minimum": 1,
                            "maximum": 520,
                        }),
                    ),
                    (
                        "order_by",
                        enumeration(
                            vec!["due", "created", "updated", "status_changed"],
                            "Sortierung (Standard due).",
                        ),
                    ),
                    ("reverse", boolean("Sortierung umkehren (Standard false).")),
                    (
                        "offset",
                        integer("So viele Treffer der Sortierung überspringen.", 0, 1_000_000, 0),
                    ),
                    ("limit", integer("Höchstzahl der Ergebnisse.", 1, 500, 100)),
                ],
                &[],
            ),
            read_only: true,
            destructive: false,
            idempotent: true,
        },
        ToolDef {
            name: "get_task",
            title: "Aufgabe lesen",
            description: "Liefert eine Aufgabe mit allen Feldern, Fortschritt, dem Baum ihrer \
                Unteraufgaben (subtasks) und ihren Kommentaren (comments, älteste zuerst; den \
                Entwurf einer Freigabe nur als Länge, ask.document.markdown_chars). \
                Adressierung über task_id oder clickup_id.",
            input_schema: object(task_ref(), &[]),
            read_only: true,
            destructive: false,
            idempotent: true,
        },
        ToolDef {
            name: "create_task",
            title: "Aufgabe anlegen",
            description: "Legt eine Aufgabe an. Nur title ist Pflicht; ohne location landet sie in \
                der Inbox. Mit parent_id entsteht eine Unteraufgabe (ihre Stelle ist die der Wurzelaufgabe). \
                Mit recurrence (und due) wird sie wiederkehrend: Erledigen oder Verwerfen legt die \
                nächste Instanz an. Mit client_ref lässt sich der Aufruf gefahrlos wiederholen (etwa \
                nach einem Timeout): Ist der Schlüssel schon bekannt, wird nichts geschrieben und die \
                damals angelegte Aufgabe kommt zurück (existing: true).",
            input_schema: object(
                with(
                    vec![
                        ("title", string("Titel (Pflicht, höchstens 500 Zeichen).")),
                        ("location", location()),
                        (
                            "parent_id",
                            string("Elternaufgabe für eine Unteraufgabe: ID, Kennung wie „ZUN-42“ oder ClickUp-ID einer importierten Aufgabe."),
                        ),
                        ("client_ref", client_ref()),
                        review_confidence(),
                    ],
                    with(task_fields(false), ask_params()),
                ),
                &["title"],
            ),
            read_only: false,
            destructive: false,
            idempotent: false,
        },
        ToolDef {
            name: "update_task",
            title: "Aufgabe ändern",
            description: "Ändert Felder einer Aufgabe (task_id oder clickup_id). Nur angegebene \
                Felder ändern sich; null entfernt optionale Werte. Stelle und Elternaufgabe ändert \
                move_task, Reservierungen claim_task/release_task. Für Zwischenstände und Notizen \
                add_comment nutzen statt die Beschreibung zu überschreiben. Löschen gibt es über MCP \
                nicht: Was wegfallen soll, bekommt status dropped. Schließen (status done \
                oder dropped) einer Aufgabe mit offenen Unteraufgaben wird ohne force abgelehnt \
                (Fehler open_subtasks, nichts wird geändert): erst die Unteraufgaben erledigen \
                oder verwerfen, oder bewusst mit force: true erneut aufrufen. Auf review geht es nur \
                mit review_confidence: high (sonst Fehler review_unsure). Wer eine \
                wiederkehrende Aufgabe (recurrence) erledigt oder verwirft, schließt nur diese \
                Instanz: Der Server legt die nächste an (neue Fälligkeit nach dem Rhythmus, gleiche \
                Stelle, ohne Unteraufgaben und Kommentare) und nennt sie im Ergebnis unter \
                next_task; die Serie endet mit recurrence: null.",
            input_schema: object(
                with(
                    with(task_ref(), vec![("title", string("Neuer Titel."))]),
                    with(
                        with(task_fields(true), ask_params()),
                        vec![
                            (
                                "deferrals",
                                json!({
                                    "type": ["integer", "null"],
                                    "minimum": 0,
                                    "maximum": MAX_DEFERRALS,
                                    "description": "Zähler der Aufschübe (defer_task) setzen, etwa 0, \
                                        nachdem entschieden ist, die Aufgabe neu zu schneiden oder \
                                        ruhen zu lassen. null wie 0.",
                                }),
                            ),
                            (
                                "force",
                                boolean("Aufgabe trotz offener Unteraufgaben schließen (Standard false). Nur nach der Warnung open_subtasks und bewusst setzen."),
                            ),
                            review_confidence(),
                            ("description_patch", text_patch("description")),
                            ("plan_patch", text_patch("plan")),
                        ],
                    ),
                ),
                &[],
            ),
            read_only: false,
            destructive: false,
            idempotent: true,
        },
        ToolDef {
            name: "defer_task",
            title: "Heute nicht",
            description: DEFER_TASK,
            input_schema: object(
                with(
                    task_ref(),
                    vec![
                        (
                            "until",
                            string("Wohin: tomorrow (Standard, morgen), next_week (Montag der nächsten Woche) oder ein Tag JJJJ-MM-TT nach heute."),
                        ),
                        (
                            "force",
                            boolean("Trotz anstehender Entscheidung verschieben (Standard false). Nur auf ausdrücklichen Wunsch des Nutzers."),
                        ),
                    ],
                ),
                &[],
            ),
            read_only: false,
            destructive: false,
            idempotent: false,
        },
        ToolDef {
            name: "move_task",
            title: "Aufgabe verschieben",
            description: "Verschiebt eine Aufgabe an eine neue Stelle und/oder unter eine andere \
                Elternaufgabe. Nur location: die Aufgabe wird an diese Stelle gelegt und von einer \
                Elternaufgabe gelöst. parent_id: wird zur Unteraufgabe. parent_id null: wird \
                eigenständig und behält ihre bisherige wirksame Stelle, sofern keine location angegeben ist.",
            input_schema: object(
                with(
                    task_ref(),
                    vec![
                        ("location", location()),
                        (
                            "parent_id",
                            nullable_string("Neue Elternaufgabe (ID, Kennung wie „ZUN-42“ oder ClickUp-ID einer importierten Aufgabe) oder null, um die Aufgabe zu lösen."),
                        ),
                    ],
                ),
                &[],
            ),
            read_only: false,
            destructive: false,
            idempotent: true,
        },
        ToolDef {
            name: "search",
            title: "Suchen",
            description: "Volltextsuche über Titel, Beschreibung und Plan von Aufgaben sowie Namen \
                von Projekten und Bereichen. Findet auch erledigte und verworfene Aufgaben, aber keine \
                gelöschten. Groß-/Kleinschreibung egal, „ä“ findet „a“ und „ae“. Eine exakte ClickUp-ID \
                findet die importierte Aufgabe.",
            input_schema: object(
                vec![
                    ("query", string("Suchbegriffe; alle Wörter müssen vorkommen.")),
                    ("limit", integer("Höchstzahl der Treffer.", 1, 200, 20)),
                ],
                &["query"],
            ),
            read_only: true,
            destructive: false,
            idempotent: true,
        },
        ToolDef {
            name: "claim_task",
            title: "Aufgabe reservieren",
            description: "Reserviert eine Aufgabe für einen Agenten mit Ablaufzeit (Dev-Modus). \
                Schlägt fehl, wenn ein anderer Agent sie gültig reserviert hat. Derselbe Agent kann \
                seine Reservierung damit verlängern.",
            input_schema: object(
                with(
                    task_ref(),
                    vec![
                        ("agent", string("Name des Agenten, z. B. „claude-code@laptop“.")),
                        ("ttl_minutes", integer("Gültigkeit in Minuten.", 1, 10080, 120)),
                        ("session_url", string(SESSION_URL)),
                    ],
                ),
                &["agent"],
            ),
            read_only: false,
            destructive: false,
            idempotent: false,
        },
        ToolDef {
            name: "release_task",
            title: "Reservierung aufheben",
            description: "Hebt die Reservierung einer Aufgabe auf. Nur der reservierende Agent darf \
                das, außer die Reservierung ist abgelaufen oder force ist true.",
            input_schema: object(
                with(
                    task_ref(),
                    vec![
                        ("agent", string("Name des reservierenden Agenten (Pflicht ohne force).")),
                        ("force", boolean("Fremde, gültige Reservierung trotzdem aufheben (Standard false).")),
                    ],
                ),
                &[],
            ),
            read_only: false,
            destructive: false,
            idempotent: true,
        },
        ToolDef {
            name: "decompose_task",
            title: "Aufgabe zerlegen",
            description: "Legt mehrere Unteraufgaben einer Aufgabe in einem Schritt an (alles oder \
                nichts). Ohne type erhalten sie den Typ aufgabe.",
            input_schema: object(
                with(
                    task_ref(),
                    vec![(
                        "subtasks",
                        json!({
                            "type": "array",
                            "description": "Die neuen Unteraufgaben in Reihenfolge.",
                            "minItems": 1,
                            "maxItems": 50,
                            "items": object(
                                vec![
                                    ("title", string("Titel (Pflicht).")),
                                    ("description", string("Beschreibung (Markdown).")),
                                    ("type", enumeration(TaskType::codes(), TYPE)),
                                    ("status", enumeration(TaskStatus::codes(), STATUS)),
                                    ("due", string(DUE)),
                                    ("remind_at", string(REMIND_AT)),
                                    ("plan", string("Plan (Markdown).")),
                                ],
                                &["title"],
                            ),
                        }),
                    )],
                ),
                &["subtasks"],
            ),
            read_only: false,
            destructive: false,
            idempotent: false,
        },
        ToolDef {
            name: "list_structure",
            title: "Struktur auflisten",
            description: "Listet Bereiche mit ihren Projekten (IDs für location, Vault-Abgleich über \
                die ID = zunder_id) sowie die Zahl offener Aufgaben in Inbox, Lose und je Projekt.",
            input_schema: object(
                vec![(
                    "include_archived",
                    boolean("Auch archivierte Bereiche und abgeschlossene Projekte (Standard false)."),
                )],
                &[],
            ),
            read_only: true,
            destructive: false,
            idempotent: true,
        },
        ToolDef {
            name: "week_balance",
            title: "Wochenbilanz",
            description: WEEK_BALANCE,
            input_schema: object(
                vec![(
                    "week",
                    string("ISO-Woche JJJJ-Www, z. B. 2026-W44. Standard: die aktuelle Woche in der Zeitzone des Servers."),
                )],
                &[],
            ),
            read_only: true,
            destructive: false,
            idempotent: true,
        },
        ToolDef {
            name: "create_area",
            title: "Bereich anlegen",
            description: "Legt einen Bereich an. Die ID ist die zunder_id im Vault-Frontmatter; eine \
                vorhandene zunder_id kann als id übergeben werden.",
            input_schema: object(
                vec![
                    ("name", string("Name (Pflicht).")),
                    ("state", enumeration(AreaState::codes(), "Zustand (Standard active).")),
                    ("vault_path", string("Pfad der Notiz im Vault (nur Info).")),
                    ("id", string("Optionale eigene ID, z. B. die zunder_id aus dem Vault (24 Zeichen; eine alte UUID wird fest umgerechnet).")),
                ],
                &["name"],
            ),
            read_only: false,
            destructive: false,
            idempotent: false,
        },
        ToolDef {
            name: "update_area",
            title: "Bereich ändern",
            description: "Ändert Name, Zustand oder Vault-Pfad eines Bereichs.",
            input_schema: object(
                vec![
                    ("area_id", string("ID des Bereichs.")),
                    ("name", string("Neuer Name.")),
                    ("state", enumeration(AreaState::codes(), "active oder archived.")),
                    ("vault_path", nullable_string("Pfad der Notiz im Vault; null entfernt ihn.")),
                ],
                &["area_id"],
            ),
            read_only: false,
            destructive: false,
            idempotent: true,
        },
        ToolDef {
            name: "create_project",
            title: "Projekt anlegen",
            description: "Legt ein Projekt in einem Bereich an. Dev-Projekte (kind dev) erlauben \
                bug, feature, feedback und review und tragen optional das GitHub-Repo.",
            input_schema: object(
                vec![
                    ("name", string("Name (Pflicht).")),
                    ("area_id", string("ID des Bereichs (Pflicht).")),
                    ("status", enumeration(ProjectStatus::codes(), "Status (Standard active).")),
                    ("kind", enumeration(ProjectKind::codes(), "Art (Standard standard).")),
                    ("repo", string("GitHub-Repo owner/name (nur bei kind dev).")),
                    ("key", string("Schlüssel für die Kennungen der Aufgaben, z. B. ZUN → ZUN-1, ZUN-2 … (Großbuchstaben und Ziffern, höchstens 10 Zeichen, eindeutig).")),
                    ("description", string("Beschreibung (Markdown).")),
                    (
                        "view",
                        enumeration(ProjectView::codes(), "Ansicht (Standard: board bei dev, sonst list)."),
                    ),
                    ("id", string("Optionale eigene ID, z. B. die zunder_id aus dem Vault (24 Zeichen; eine alte UUID wird fest umgerechnet).")),
                ],
                &["name", "area_id"],
            ),
            read_only: false,
            destructive: false,
            idempotent: false,
        },
        ToolDef {
            name: "update_project",
            title: "Projekt ändern",
            description: "Ändert Felder eines Projekts, auch den Bereich (area_id).",
            input_schema: object(
                vec![
                    ("project_id", string("ID des Projekts.")),
                    ("name", string("Neuer Name.")),
                    ("area_id", string("Neuer Bereich.")),
                    ("status", enumeration(ProjectStatus::codes(), "active, paused oder completed.")),
                    ("kind", enumeration(ProjectKind::codes(), "standard oder dev.")),
                    ("repo", nullable_string("GitHub-Repo owner/name; null entfernt es.")),
                    ("key", nullable_string("Schlüssel für die Kennungen (z. B. ZUN); null entfernt ihn. Vergebene Kennungen bleiben, neue Aufgaben zählen unter dem neuen Schlüssel.")),
                    ("description", nullable_string("Beschreibung (Markdown); null entfernt sie.")),
                    (
                        "view",
                        json!({
                            "type": ["string", "null"],
                            "enum": [ProjectView::List.as_str(), ProjectView::Board.as_str(), null],
                            "description": "list oder board; null stellt den Standard der Art wieder her.",
                        }),
                    ),
                ],
                &["project_id"],
            ),
            read_only: false,
            destructive: false,
            idempotent: true,
        },
        ToolDef {
            name: "start_flame",
            title: "Flamme starten",
            description: "Startet eine Flamme (Deep-Work-Block) an einer Aufgabe. Eine laufende \
                Flamme an einer anderen Aufgabe endet dabei. Ist Timing angebunden, startet ein \
                Timer in Timing (timing_ref); sonst werden nur Start- und Endzeit gespeichert. \
                Das Ergebnis sagt, ob Timing genutzt wurde.",
            input_schema: object(task_ref(), &[]),
            read_only: false,
            destructive: false,
            idempotent: true,
        },
        ToolDef {
            name: "stop_flame",
            title: "Flamme beenden",
            description: "Beendet die laufende Flamme einer Aufgabe und stoppt den zugehörigen \
                Timing-Timer, falls er noch läuft. Ohne task_id und clickup_id endet die gerade \
                laufende Flamme, wo immer sie brennt.",
            input_schema: object(task_ref(), &[]),
            read_only: false,
            destructive: false,
            idempotent: false,
        },
        ToolDef {
            name: "get_task_history",
            title: "Änderungsprotokoll",
            description: "Liefert das Änderungsprotokoll einer Aufgabe (auch gelöschter): jede \
                Feldänderung mit Wert, Zeitpunkt und Quelle (web, api:<token>, mcp:<token>, server).",
            input_schema: object(
                with(
                    task_ref(),
                    vec![(
                        "limit",
                        integer("Höchstzahl der Einträge (die neuesten).", 1, 1000, 100),
                    )],
                ),
                &[],
            ),
            read_only: true,
            destructive: false,
            idempotent: true,
        },
        ToolDef {
            name: "upload_attachment",
            title: "Anhang für eine Rückfrage anlegen",
            description: UPLOAD_ATTACHMENT,
            input_schema: object(
                vec![
                    (
                        "kind",
                        enumeration(
                            vec!["image", "mockup"],
                            "image: Screenshot; mockup: klickbares HTML-Mockup.",
                        ),
                    ),
                    (
                        "html",
                        string(
                            "Nur bei mockup und ohne Terminal: das HTML-Dokument selbst \
                            (eigenständig, ohne externe Dateien).",
                        ),
                    ),
                    (
                        "data_base64",
                        string(
                            "Nur bei image und ohne Terminal: die Bilddatei als Base64 (auch als \
                            data:-URL), höchstens 2 MB.",
                        ),
                    ),
                ],
                &["kind"],
            ),
            read_only: false,
            destructive: false,
            idempotent: false,
        },
        ToolDef {
            name: "add_comment",
            title: "Aufgabe kommentieren",
            description: "Schreibt einen Kommentar an eine Aufgabe, z. B. einen Zwischenstand, \
                ein Ergebnis oder eine offene Frage; die Beschreibung bleibt unverändert. Kommentare \
                liefert get_task (comments).",
            input_schema: object(
                with(
                    task_ref(),
                    vec![
                        ("body", string("Text des Kommentars (Markdown, nicht leer).")),
                        (
                            "author",
                            string(
                                "Wer schreibt, z. B. „claude-code@laptop“. Standard: Name des \
                                Tokens bzw. der verbundenen App.",
                            ),
                        ),
                    ],
                ),
                &["body"],
            ),
            read_only: false,
            destructive: false,
            idempotent: false,
        },
        ToolDef {
            name: "list_goals",
            title: "Ziele auflisten",
            description: LIST_GOALS,
            input_schema: object(
                vec![(
                    "include_closed",
                    boolean("Auch geschlossene Ziele (Standard false)."),
                )],
                &[],
            ),
            read_only: true,
            destructive: false,
            idempotent: true,
        },
        ToolDef {
            name: "create_goal",
            title: "Ziel anlegen",
            description: "Legt ein Ziel an (aktiv). Nur name ist Pflicht. Ziele pflegt Claude, nicht \
                Ruben; es gibt kein Löschwerkzeug, geschlossen wird über update_goal mit state closed.",
            input_schema: object(
                with(vec![("name", string("Name des Ziels (Pflicht)."))], goal_fields(false)),
                &["name"],
            ),
            read_only: false,
            destructive: false,
            idempotent: false,
        },
        ToolDef {
            name: "update_goal",
            title: "Ziel ändern",
            description: "Ändert Felder eines Ziels; nur angegebene ändern sich, null entfernt \
                optionale Werte. Schließen: state closed (wieder öffnen: active).",
            input_schema: object(
                with(
                    vec![
                        ("goal_id", string("ID des Ziels.")),
                        ("name", string("Neuer Name.")),
                        ("state", enumeration(GoalState::codes(), "active oder closed.")),
                    ],
                    goal_fields(true),
                ),
                &["goal_id"],
            ),
            read_only: false,
            destructive: false,
            idempotent: true,
        },
        ToolDef {
            name: "plan_day",
            title: "Tag planen",
            description: PLAN_DAY,
            input_schema: object(
                vec![
                    (
                        "date",
                        string("Der Tag (JJJJ-MM-TT). Standard: heute in der Zeitzone des Servers."),
                    ),
                    (
                        "task_ids",
                        json!({
                            "type": "array",
                            "description": "Geordnete Aufgaben des Tages (IDs oder Kennungen wie „ZUN-42“), die wichtigste zuerst. Leer: der Plan des Tages wird geleert. Nicht zusammen mit entries.",
                            "items": {"type": "string", "minLength": 1},
                        }),
                    ),
                    (
                        "entries",
                        json!({
                            "type": "array",
                            "description": "Statt task_ids, für Claude: geordnete Einträge mit Sicherheit und Begründung, der wichtigste zuerst. Geplant werden nur die ab der Schwelle, die übrigen werden Vorschläge unter Heute.",
                            "items": {
                                "type": "object",
                                "additionalProperties": false,
                                "properties": {
                                    "task_id": {"type": "string", "minLength": 1, "description": "ID oder Kennung wie „ZUN-42“."},
                                    "confidence": {"type": "number", "minimum": 0, "maximum": 1, "description": "Wie sicher gehört die Aufgabe an diese Stelle des Tages (0–1)?"},
                                    "reason": {"type": "string", "minLength": 1, "maxLength": 300, "description": "Ein Satz, warum."},
                                },
                                "required": ["task_id", "confidence", "reason"],
                            },
                        }),
                    ),
                    ("agent", string("Name des Agenten wie bei claim_task (nur mit entries; Standard: Name des Tokens).")),
                ],
                &[],
            ),
            read_only: false,
            destructive: true,
            idempotent: true,
        },
        ToolDef {
            name: "suggest_goal",
            title: "Ziel vorschlagen",
            description: SUGGEST_GOAL,
            input_schema: object(
                with(
                    task_ref(),
                    vec![
                        (
                            "goal_id",
                            string("ID eines aktiven Ziels (list_goals), „none“ oder „unclear“."),
                        ),
                        (
                            "confidence",
                            json!({"type": "number", "minimum": 0, "maximum": 1, "description": "Sicherheit 0–1; Pflicht außer bei unclear."}),
                        ),
                        ("reason", string("Begründung in einem Satz (höchstens 300 Zeichen), nennt den Bezug.")),
                        ("agent", string("Name des Agenten, z. B. „claude-code@laptop“.")),
                    ],
                ),
                &["goal_id", "reason", "agent"],
            ),
            read_only: false,
            destructive: false,
            idempotent: false,
        },
        ToolDef {
            name: "goal_input",
            title: "Ziel-Input",
            description: GOAL_INPUT,
            input_schema: object(
                vec![(
                    "week",
                    string("ISO-Woche JJJJ-Www, z. B. 2026-W47. Standard: die aktuelle Woche in der Zeitzone des Servers."),
                )],
                &[],
            ),
            read_only: true,
            destructive: false,
            idempotent: true,
        },
        ToolDef {
            name: "done_log",
            title: "Logbuch",
            description: DONE_LOG,
            input_schema: object(
                vec![
                    (
                        "from",
                        string("Erster Tag (JJJJ-MM-TT, inklusive). Standard: 13 Tage vor to."),
                    ),
                    (
                        "to",
                        string("Letzter Tag (JJJJ-MM-TT, inklusive). Standard: heute in der Zeitzone des Servers."),
                    ),
                ],
                &[],
            ),
            read_only: true,
            destructive: false,
            idempotent: true,
        },
        ToolDef {
            name: "set_week_focus",
            title: "Fokus der Woche setzen",
            description: SET_WEEK_FOCUS,
            input_schema: object(
                vec![
                    ("week", string("ISO-Woche JJJJ-Www, z. B. 2026-W52 (Pflicht).")),
                    (
                        "text",
                        json!({
                            "type": ["string", "null"],
                            "maxLength": MAX_WEEK_FOCUS_CHARS,
                            "description": "Der Fokus in einem Satz, ohne Markdown (Pflicht); null oder leer löscht ihn.",
                        }),
                    ),
                    (
                        "url",
                        nullable_string("http(s)-Link zur Woche in Laterne (optional)."),
                    ),
                ],
                &["week", "text"],
            ),
            read_only: false,
            destructive: false,
            idempotent: true,
        },
        ToolDef {
            name: "answer_question",
            title: "Rückfrage beantworten",
            description: ANSWER_QUESTION,
            input_schema: object(
                with(
                    task_ref(),
                    vec![
                        (
                            "ask_comment_id",
                            string("ID des Frage-Kommentars (der neueste mit ask)."),
                        ),
                        (
                            "answers",
                            json!({
                                "type": "array",
                                "maxItems": MAX_ASK_QUESTIONS,
                                "description": "Je Frage eine Antwort, in der Reihenfolge der Fragen.",
                                "items": {
                                    "type": "object",
                                    "properties": {
                                        "selected": {
                                            "type": "array",
                                            "items": {"type": "string"},
                                            "maxItems": MAX_ASK_OPTIONS,
                                            "description": "Gewählte Optionen (label).",
                                        },
                                        "other": {
                                            "type": "string",
                                            "maxLength": MAX_ANSWER_CHARS,
                                            "description": "Eigene Antwort in Worten.",
                                        },
                                    },
                                    "additionalProperties": false,
                                },
                            }),
                        ),
                        (
                            "verdict",
                            enumeration(
                                vec!["approved", "changes"],
                                "Nur bei einer Freigabe: freigeben oder Änderungen anfordern \
                                (Standard: approved, wenn alle Entscheidungen passen).",
                            ),
                        ),
                        (
                            "decisions",
                            json!({
                                "type": "array",
                                "maxItems": MAX_ASK_DECISIONS,
                                "description": "Nur bei einer Freigabe: je Entscheidung, ob sie passt; \
                                    fehlende passen.",
                                "items": {
                                    "type": "object",
                                    "properties": {
                                        "ok": {"type": "boolean"},
                                        "note": {
                                            "type": "string",
                                            "maxLength": MAX_ANSWER_CHARS,
                                            "description": "Was sich ändern soll (Pflicht bei ok: false).",
                                        },
                                    },
                                    "required": ["ok"],
                                    "additionalProperties": false,
                                },
                            }),
                        ),
                        (
                            "note",
                            json!({
                                "type": "string",
                                "maxLength": MAX_ANSWER_CHARS,
                                "description": "Anmerkung zur Antwort (optional).",
                            }),
                        ),
                    ],
                ),
                &["ask_comment_id"],
            ),
            read_only: false,
            destructive: false,
            idempotent: false,
        },
    ]
}
